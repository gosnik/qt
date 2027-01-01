use super::*;
use anyhow::bail;
use sha2::{Digest, Sha256};

const ITEM_LIMIT: usize = 8192;
const ISSUE_LIMIT: usize = 512;

fn problem(p: Option<&crate::TwinePassage>, error: anyhow::Error) -> Issue {
    Issue {
        passage: p.map(|p| p.name.as_str().into()),
        span: None,
        line: None,
        choice: None,
        message: format!("{error:#}").chars().take(512).collect(),
    }
}

impl TwineSource {
    fn check_format(&self) -> Result<()> {
        ensure!(
            self.format() == crate::TwineFormat::SugarCube2373,
            "Expected SugarCube 2.37.3"
        );
        Ok(())
    }

    pub(crate) fn passage_issues(&self, scripted: bool) -> Vec<Issue> {
        let mut issues = Vec::new();
        let mut report = |passage, error| issues.push(problem(passage, error));
        if scripted {
            report(
                None,
                anyhow::anyhow!("Story scripts require target runtime review"),
            );
        }
        if let Err(error) = self.check_format() {
            report(None, error);
            return issues;
        }
        if let Err(error) = self.validate_theme() {
            report(self.passages().iter().find(|p| p.is_stylesheet()), error);
        }
        let mut names = BTreeSet::new();
        let mut initial = State::new();
        let mut invalid_initial = false;
        let mut ready = Vec::new();
        for p in self.passages().iter().filter(|p| !p.is_stylesheet()) {
            if p.is_playable_for(crate::TwineFormat::SugarCube2373) {
                names.insert(p.name.as_str());
            }
            if let Err(error) = declaration(p, &p.body, &mut initial) {
                if p.is_initialization_for(crate::TwineFormat::SugarCube2373) {
                    // Never validate against a partially parsed initializer.
                    invalid_initial = true;
                    report(
                        Some(p),
                        error.context(
                            "Initialization failed. Variable checks assume no initial state",
                        ),
                    );
                } else {
                    report(Some(p), error);
                }
            } else if p.is_playable_for(crate::TwineFormat::SugarCube2373) {
                ready.push(p);
            }
        }
        // Check conflicting tags even on stylesheet passages, which are not
        // otherwise passed to the declaration parser.
        for p in self.passages().iter().filter(|p| p.is_stylesheet()) {
            if let Err(error) = init_tags(p) {
                invalid_initial = true;
                report(Some(p), error);
            }
        }
        if invalid_initial {
            initial.clear();
        }
        let start = self.metadata()["start"].as_str().unwrap_or("Start");
        if !names.contains(start) {
            report(None, anyhow::anyhow!("Invalid entry passage"));
        }
        let mut budget = ITEM_LIMIT;
        let mut parsed = BTreeMap::new();
        for p in ready {
            if issues.len() >= ISSUE_LIMIT {
                break;
            }
            if budget == 0 {
                issues.push(problem(
                    None,
                    anyhow::anyhow!(
                        "Preview item limit reached. Remaining passages were not checked."
                    ),
                ));
                break;
            }
            let review = Review {
                name: p.name.as_str().into(),
                issues: &mut issues,
            };
            match parse_body(p, &initial, &names, &mut budget, Some(review), None) {
                Ok(items) => {
                    parsed.insert(p.name.clone(), items);
                }
                Err(error) => issues.push(problem(Some(p), error)),
            }
        }
        if issues.is_empty()
            && let Err(error) = self.check_includes(&parsed)
        {
            issues.push(problem(None, error));
        }
        if issues.is_empty() {
            let story = Story {
                testing: false,
                revision: String::new(),
                initial,
                start: String::new(),
                passages: parsed,
            };
            if let Err(error) = story.validate_inventory() {
                issues.push(problem(None, error));
            }
        }
        if issues.len() >= ISSUE_LIMIT {
            issues.truncate(ISSUE_LIMIT);
            issues.push(problem(
                None,
                anyhow::anyhow!("Review limit reached. Fix these issues and check again."),
            ));
        }
        issues
    }

    // Count every occurrence, including inactive branches and every possible
    // test entry. Neither playback nor the passage map needs to expand a tree.
    fn check_includes(&self, parsed: &BTreeMap<String, Vec<Item>>) -> Result<()> {
        struct Budget<'a> {
            passages: &'a BTreeMap<String, Vec<Item>>,
            sizes: BTreeMap<&'a str, usize>,
            path: Vec<&'a str>,
            items: usize,
            bytes: usize,
        }
        impl<'a> Budget<'a> {
            fn enter(&mut self, name: &'a str) -> Result<()> {
                ensure!(
                    !self.path.contains(&name),
                    "Recursive include of “{name}” from {}",
                    self.path.join(" → ")
                );
                ensure!(self.path.len() <= 8, "Include depth exceeded at “{name}”");
                self.bytes = self
                    .bytes
                    .checked_sub(self.sizes[name])
                    .context("Expanded story exceeds 16 MiB")?;
                self.path.push(name);
                self.visit(&self.passages[name])?;
                self.path.pop();
                Ok(())
            }
            fn visit(&mut self, items: &'a [Item]) -> Result<()> {
                self.items = self
                    .items
                    .checked_sub(items.len())
                    .context("Expanded story exceeds preview item limit")?;
                for item in items {
                    match item {
                        Item::Include { target, .. } => self.enter(target)?,
                        Item::Conditional(_, yes, no) => {
                            self.visit(yes)?;
                            self.visit(no)?;
                        }
                        _ => (),
                    }
                }
                Ok(())
            }
        }
        let mut budget = Budget {
            passages: parsed,
            sizes: self
                .passages()
                .iter()
                .map(|p| (p.name.as_str(), p.body.len()))
                .collect(),
            path: vec![],
            items: ITEM_LIMIT,
            bytes: 16 * 1024 * 1024,
        };
        for name in parsed.keys() {
            budget.enter(name)?;
        }
        Ok(())
    }

    pub fn sugarcube(&self) -> Result<Story> {
        self.check_format()?;
        ensure!(
            self.scripts().iter().all(|s| s.trim().is_empty()),
            "Story scripts require target runtime review"
        );
        ensure!(self.passages().len() <= 512, "Too many preview passages");
        self.validate_theme()?;
        let mut initial = State::new();
        let mut names = BTreeSet::new();
        for p in self.passages() {
            init_tags(p)?;
            if p.is_stylesheet() {
                continue;
            }
            declaration(p, &p.body, &mut initial)?;
            if p.is_playable_for(crate::TwineFormat::SugarCube2373) {
                names.insert(p.name.as_str());
            }
        }
        let start = self.metadata()["start"].as_str().unwrap_or("Start");
        ensure!(names.contains(start), "Invalid entry passage");
        let mut passages = BTreeMap::new();
        let mut budget = ITEM_LIMIT;
        for p in self.passages() {
            if !p.is_playable_for(crate::TwineFormat::SugarCube2373) {
                continue;
            }
            let items = parse_body(p, &initial, &names, &mut budget, None, None)?;
            passages.insert(p.name.clone(), items);
        }
        self.check_includes(&passages)?;
        let story = Story {
            testing: false,
            revision: format!("{:x}", Sha256::digest(self.original().as_bytes())),
            initial,
            start: start.into(),
            passages,
        };
        story.validate_inventory()?;
        Ok(story)
    }
}

// Wiki markers inside a validated image URL are data, including `//` in
// base64. Keep checking every other byte, including macros and link targets.
fn unsupported_wiki(p: &crate::TwinePassage, body: &str) -> bool {
    const MARKERS: &[&str] = &[
        "/%", "/*", "{{{", "\"\"\"", "@@", "~~", "//", "__", "''", "\\",
    ];
    let unsupported = |text: &str| MARKERS.iter().any(|marker| text.contains(marker));
    if !p.is_playable() {
        return unsupported(body);
    }
    let mut rest = body;
    let mut unchecked = body;
    while let Some(index) = rest.find(['<', '[']) {
        rest = &rest[index..];
        // Images in macros and links are unsupported, including an apparent
        // image starting at the second byte of a wiki link (`[[img[...`).
        if rest.starts_with("<<") {
            let Some((macro_body, tail)) = rest.split_once(">>") else {
                break;
            };
            if macro_body.contains("[img[") {
                return true;
            }
            rest = tail;
        } else if rest.starts_with("[[") {
            let Some((link_body, tail)) = rest.split_once("]]") else {
                break;
            };
            if link_body.contains("[img[") {
                return true;
            }
            rest = tail;
        } else if rest.starts_with("[img[") {
            if let Ok((_, tail)) = crate::twine::theme::inline_png(rest) {
                let prefix_len = unchecked.len() - rest.len();
                if unsupported(&unchecked[..prefix_len]) {
                    return true;
                }
                unchecked = tail;
                rest = tail;
            } else {
                rest = &rest[1..];
            }
        } else {
            rest = &rest[1..];
        }
    }
    unsupported(unchecked)
}

fn declaration(p: &crate::TwinePassage, body: &str, initial: &mut State) -> Result<()> {
    init_tags(p)?;
    ensure!(body.len() <= 64 * 1024, "{} exceeds preview size", p.name);
    ensure!(
        !p.tags.iter().any(|t| matches!(
            t.as_str(),
            "script"
                | "stylesheet"
                | "widget"
                | "annotation"
                | "Twine.image"
                | "Twine.audio"
                | "Twine.private"
                | "Twine.system"
                | "nobr"
        )),
        "{} has unsupported special tags",
        p.name
    );
    ensure!(
        !unsupported_wiki(p, body),
        "{} contains unsupported wiki markup or comments",
        p.name
    );
    if p.is_initialization_for(crate::TwineFormat::SugarCube2373) {
        let mut rest = body.trim();
        let mut declared = initial.clone();
        while !rest.is_empty() {
            let (key, effect) = assignment(mac(&mut rest).with_context(|| p.name.clone())?, None)
                .with_context(|| p.name.clone())?;
            let Effect::Set(_, value) = effect else {
                bail!("Only literal initializers supported")
            };
            ensure!(
                declared.len() < 64 && declared.insert(key, value).is_none(),
                "{}: duplicate or excessive variables",
                p.name
            );
            rest = rest.trim_start();
        }
        *initial = declared;
    } else {
        ensure!(
            !p.name.starts_with("Story")
                && !matches!(
                    p.name.as_str(),
                    "PassageHeader"
                        | "PassageFooter"
                        | "PassageReady"
                        | "PassageDone"
                        | "Interface"
                        | "MenuOptions"
                        | "MenuShare"
                ),
            "Unsupported special passage {}",
            p.name
        );
    }
    Ok(())
}

fn init_tags(p: &crate::TwinePassage) -> Result<()> {
    let count = p.tags.iter().filter(|t| *t == "init").count();
    if count == 0 {
        return Ok(());
    }
    ensure!(
        count == 1
            && !p.name.starts_with("Story")
            && !matches!(
                p.name.as_str(),
                "PassageHeader"
                    | "PassageFooter"
                    | "PassageReady"
                    | "PassageDone"
                    | "Interface"
                    | "MenuOptions"
                    | "MenuShare"
            )
            && !p.tags.iter().any(|t| matches!(
                t.as_str(),
                "script"
                    | "stylesheet"
                    | "widget"
                    | "annotation"
                    | "nobr"
                    | "Twine.image"
                    | "Twine.audio"
                    | "Twine.private"
                    | "Twine.system"
            )),
        "{} has conflicting initialization tags or name",
        p.name
    );
    Ok(())
}

fn parse_body(
    p: &crate::TwinePassage,
    initial: &State,
    names: &BTreeSet<&str>,
    budget: &mut usize,
    review: Option<Review<'_>>,
    fields: Option<&mut Vec<StateField>>,
) -> Result<Vec<Item>> {
    let body = p.body.as_str();
    let mut parser = Parser {
        fields,
        review,
        rest: body,
        body,
        vars: initial,
        names,
        budget,
    };
    let items = parser
        .sequence(0, false)
        .with_context(|| format!("{} at body byte {}", p.name, body.len() - parser.rest.len()))?;
    ensure!(
        parser.rest.is_empty(),
        "Unexpected closing macro in {}",
        p.name
    );

    Ok(items)
}

pub(super) fn variable(token: &str) -> Result<&str> {
    let v = token
        .strip_prefix('$')
        .context("Expected a story variable")?;
    ensure!(
        v.len() <= 64
            && v.starts_with(|c: char| c.is_ascii_alphabetic())
            && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
        "Invalid variable"
    );
    Ok(v)
}

// An array's only scalar read is its count. Keep writes on the bare-variable grammar.
pub(super) fn scalar_read<'a>(token: &'a str, vars: &State) -> Result<&'a str> {
    let count = token.strip_suffix(".length");
    let name = variable(count.unwrap_or(token))?;
    let value = vars
        .get(name)
        .with_context(|| format!("Uninitialized variable {name}"))?;
    ensure!(
        count.is_some() == matches!(value, Scalar::Inventory(_)),
        "Use .length only on a declared inventory to read its count"
    );
    Ok(name)
}

pub(super) fn item_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub(super) fn inventory_call<'a>(expr: &'a str, method: &str) -> Result<(&'a str, &'a str)> {
    let (var, call) = expr
        .split_once('.')
        .context("Expected an inventory method")?;
    let name = variable(var)?;
    let item = call
        .strip_prefix(method)
        .and_then(|s| s.strip_prefix("(\""))
        .and_then(|s| s.strip_suffix("\")"))
        .context("Expected a static quoted inventory item")?;
    ensure!(item_name(item), "Invalid inventory item name");
    Ok((name, item))
}

fn mac<'a>(rest: &mut &'a str) -> Result<&'a str> {
    let (body, tail) = rest
        .strip_prefix("<<")
        .and_then(|s| s.split_once(">>"))
        .context("Expected a complete macro")?;
    *rest = tail;
    Ok(body.trim())
}

pub(super) fn integer(token: &str) -> Result<i32> {
    let digits = token.strip_prefix(['+', '-']).unwrap_or(token);
    ensure!(
        digits.len() == 1 || !digits.starts_with('0'),
        "Use decimal integers without leading zeroes"
    );
    token.parse().context("Expected a signed 32-bit integer")
}

// Only literal, unescaped inventory names are accepted. Keep their original
// order for native replay and snapshots, independent of the sorted Test picker.
fn literal_inventory(literal: &str) -> Result<Scalar> {
    let body = literal
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .context("Expected a complete inventory array")?;
    let mut items = Vec::new();
    if !body.trim().is_empty() {
        for token in body.split(',') {
            let name = token
                .trim()
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .filter(|s| item_name(s))
                .context("Expected a quoted inventory item name")?;
            ensure!(items.len() < 64, "Inventory exceeds 64 items");
            ensure!(!items.iter().any(|s| s == name), "Duplicate inventory item");
            items.push(name.to_owned());
        }
    }
    Ok(Scalar::Inventory(Arc::new(items)))
}

fn assignment(statement: &str, vars: Option<&State>) -> Result<(String, Effect)> {
    let tokens = statement.split_whitespace().collect::<Vec<_>>();
    let ["set", name, "to", expr @ ..] = tokens.as_slice() else {
        bail!("Expected set assignment")
    };
    let key = variable(name)?;
    let existing = vars.and_then(|v| v.get(key));
    ensure!(
        vars.is_none() || existing.is_some(),
        "Uninitialized variable {name}"
    );
    let effect = match expr {
        [first, ..] if first.starts_with('[') => {
            let offset = statement.find('[').context("Missing inventory")?;
            let value = literal_inventory(&statement[offset..])?;
            if vars.is_some() {
                ensure!(
                    matches!(existing, Some(Scalar::Inventory(_))),
                    "Only an existing inventory can be replaced with an array"
                );
            }
            Effect::Set(key.into(), value)
        }
        [v] => {
            let value = match *v {
                "true" => Scalar::Flag(true),
                "false" => Scalar::Flag(false),
                _ => Scalar::Counter(integer(v).context("Expected a Boolean or integer")?),
            };
            ensure!(existing.is_none_or(|old|std::mem::discriminant(old)==std::mem::discriminant(&value)),"Type change for {name}");
            Effect::Set(key.into(), value)
        }
        [lhs, "+", n] if lhs == name && matches!(existing, Some(Scalar::Counter(_))) => {
            Effect::Add(key.into(), integer(n)?)
        }
        _ => bail!("Unsupported effect on {name}"),
    };
    Ok((key.into(), effect))
}

fn click_effect(statement: &str, vars: &State) -> Result<(String, Effect)> {
    if let Some(expr) = statement.strip_prefix("run ") {
        for method in ["pushUnique", "delete"] {
            if let Ok((name, item)) = inventory_call(expr, method) {
                ensure!(
                    matches!(vars.get(name), Some(Scalar::Inventory(_))),
                    "Uninitialized or non-inventory variable"
                );
                let effect = if method == "pushUnique" {
                    Effect::Acquire(name.into(), item.into())
                } else {
                    Effect::Remove(name.into(), item.into())
                };
                return Ok((name.into(), effect));
            }
        }
        bail!("Unsupported inventory operation");
    }
    assignment(statement, Some(vars))
}

struct Review<'a> {
    name: std::sync::Arc<str>,
    issues: &'a mut Vec<Issue>,
}

struct Parser<'a, 'f> {
    fields: Option<&'f mut Vec<StateField>>,
    review: Option<Review<'a>>,
    rest: &'a str,
    body: &'a str,
    vars: &'a State,
    names: &'a BTreeSet<&'a str>,
    budget: &'a mut usize,
}

impl Parser<'_, '_> {
    // Only recover at a known token boundary. The compiler never installs
    // a review sink, so a bad expression cannot yield a playable story.
    fn checked<T>(
        &mut self,
        result: Result<T>,
        span: std::ops::Range<usize>,
        choice: Option<&str>,
    ) -> Result<Option<T>> {
        let Err(error) = result else {
            return result.map(Some);
        };
        let Some(review) = &mut self.review else {
            return Err(error);
        };
        ensure!(review.issues.len() < ISSUE_LIMIT, "Review limit reached");
        review.issues.push(Issue {
            passage: Some(review.name.clone()),
            line: Some(
                1 + self.body[..span.start]
                    .bytes()
                    .filter(|b| *b == b'\n')
                    .count(),
            ),
            span: Some(span),
            choice: choice.map(|label| label.chars().take(96).collect()),
            message: format!("{error:#}").chars().take(512).collect(),
        });
        Ok(None)
    }

    fn choice(
        &mut self,
        label: &str,
        target: &str,
        effects: Vec<Effect>,
        span: std::ops::Range<usize>,
        blocked: bool,
    ) -> Result<Option<Item>> {
        if blocked {
            self.checked::<()>(
                Err(anyhow::anyhow!("Choice depends on an unresolved condition")),
                span.clone(),
                Some(label),
            )?;
        }
        self.checked(self.link(label, target, effects), span, Some(label))
    }

    fn link(&self, label: &str, target: &str, effects: Vec<Effect>) -> Result<Item> {
        ensure!(!label.trim().is_empty(), "Choice label is empty");
        ensure!(
            self.names.contains(target),
            "Missing destination “{target}”"
        );
        ensure!(
            ![label, target]
                .iter()
                .any(|s| s.contains(['$', '[', ']', '<', '>', '\\', '"', '\n'])),
            "Unsupported dynamic link: {label}"
        );
        let offset = (target.as_ptr() as usize)
            .checked_sub(self.body.as_ptr() as usize)
            .context("Invalid link span")?;
        let target_range = offset..offset + target.len();
        ensure!(
            self.body.get(target_range.clone()) == Some(target),
            "Invalid source reference"
        );
        Ok(Item::Choice(Link {
            target_range,
            bare: std::ptr::eq(label, target),
            label: label.into(),
            target: target.into(),
            effects,
        }))
    }

    // Lower elseif to the preceding false arm so retargeting, route
    // evidence and playback all see the same first-matching branch.
    fn conditional(
        &mut self,
        expr: &str,
        span: std::ops::Range<usize>,
        depth: usize,
        blocked: bool,
        label: &str,
    ) -> Result<Option<Item>> {
        ensure!(depth < 12, "Conditional nesting limit exceeded");
        let result = Guard::parse(
            expr,
            self.vars,
            self.body,
            self.fields.as_deref_mut(),
            label,
        );
        let test = self.checked(result, span, None)?;
        let blocked = blocked || test.is_none();
        let yes = self.sequence(depth + 1, blocked)?;
        let no = if self.rest.starts_with("<<elseif ") {
            ensure!(*self.budget > 0, "Preview item limit exceeded");
            *self.budget -= 1;
            let start = self.body.len() - self.rest.len();
            let next = mac(&mut self.rest)?
                .strip_prefix("elseif ")
                .context("Missing elseif expression")?;
            let span = start..self.body.len() - self.rest.len();
            self.conditional(next, span, depth + 1, blocked, "Else if")?
                .into_iter()
                .collect()
        } else if let Some(tail) = self.rest.strip_prefix("<<else>>") {
            self.rest = tail;
            self.sequence(depth + 1, blocked)?
        } else {
            vec![]
        };
        Ok(test.map(|test| Item::Conditional(test, yes, no)))
    }

    fn sequence(&mut self, depth: usize, blocked: bool) -> Result<Vec<Item>> {
        ensure!(depth <= 12, "Conditional nesting limit exceeded");
        let mut items = Vec::new();
        while !self.rest.is_empty() {
            ensure!(*self.budget > 0, "Preview item limit exceeded");
            *self.budget -= 1;
            if self.rest.starts_with("<<else>>")
                || self.rest.starts_with("<<elseif ")
                || self.rest.starts_with("<</if>>")
            {
                break;
            }
            let start = self.body.len() - self.rest.len();
            let item = if self.rest.starts_with("<<") {
                let command = mac(&mut self.rest)?;
                let span = start..self.body.len() - self.rest.len();
                if let Some(expr) = command.strip_prefix("if ") {
                    let branch = self.conditional(expr, span, depth, blocked, "If")?;
                    self.rest = self
                        .rest
                        .strip_prefix("<</if>>")
                        .context("Missing end of if")?;
                    let Some(item) = branch else { continue };
                    item
                } else if let Some(args) = command.strip_prefix("include ") {
                    let result = (|| {
                        let target = args
                            .trim()
                            .strip_prefix('"')
                            .and_then(|v| v.strip_suffix('"'))
                            .context("Expected one double-quoted passage name")?;
                        ensure!(
                            !target.contains(['$', '[', ']', '<', '>', '\\', '"', '\n', '\r']),
                            "Unsupported dynamic include"
                        );
                        ensure!(
                            self.names.contains(target),
                            "Missing included passage “{target}”"
                        );
                        let start = target.as_ptr() as usize - self.body.as_ptr() as usize;
                        Ok(Item::Include {
                            target: target.into(),
                            range: start..start + target.len(),
                        })
                    })();
                    let Some(include) = self.checked(result, span, None)? else {
                        continue;
                    };
                    include
                } else if let Some(expr) = command.strip_prefix("print ") {
                    let result = scalar_read(expr.trim(), self.vars);
                    let Some(name) = self.checked(result, span, None)? else {
                        continue;
                    };
                    Item::Print(name.into())
                } else if let Some(args) = command
                    .strip_prefix("link \"")
                    .and_then(|s| s.strip_suffix('"'))
                {
                    let (label, target) = args
                        .split_once("\" \"")
                        .context("Expected quoted link label and target")?;
                    let mut effects = vec![];
                    let mut count = 0;
                    loop {
                        let effect_start = self.body.len() - self.rest.len();
                        let effect = mac(&mut self.rest)
                            .with_context(|| format!("Incomplete choice {label}"))?;
                        if effect == "/link" {
                            break;
                        }
                        count += 1;
                        ensure!(count <= 32, "Too many effects in {label}");
                        let statement = effect;
                        let assignment = click_effect(effect, self.vars)
                            .with_context(|| format!("Choice {label}"));
                        if let Some((_, effect)) = self.checked(
                            assignment,
                            effect_start..self.body.len() - self.rest.len(),
                            Some(label),
                        )? {
                            if let Some(fields) = self.fields.as_deref_mut()
                                && !matches!(
                                    effect,
                                    Effect::Acquire(..)
                                        | Effect::Remove(..)
                                        | Effect::Set(_, Scalar::Inventory(_))
                                )
                            {
                                fields.push(StateField::assignment(
                                    self.body,
                                    statement,
                                    &effect,
                                    Some(label),
                                )?);
                            }
                            effects.push(effect);
                        }
                    }
                    let Some(item) = self.choice(label, target, effects, span, blocked)? else {
                        continue;
                    };
                    item
                } else {
                    self.checked::<()>(
                        Err(anyhow::anyhow!("Unsupported macro {command}")),
                        span,
                        None,
                    )?;
                    continue;
                }
            } else if self.rest.starts_with("[img[") {
                let (_, tail) = crate::twine::theme::inline_png(self.rest)
                    .context("Unsupported inline image")?;
                self.rest = tail;
                // Images are reviewed and rendered by the target runtime.
                // The native text preview has no image effect.
                continue;
            } else if let Some(after) = self.rest.strip_prefix("[[") {
                let (inner, tail) = after.split_once("]]").context("Unclosed link")?;
                self.rest = tail;
                let span = start..self.body.len() - self.rest.len();
                let Some((label, target)) = self.checked(
                    crate::twine::link_parts(inner).context("Invalid link"),
                    span.clone(),
                    None,
                )?
                else {
                    continue;
                };
                let Some(item) = self.choice(label, target, vec![], span, blocked)? else {
                    continue;
                };
                item
            } else {
                let end = self.rest.find(['<', '[', '$']).unwrap_or(self.rest.len());
                ensure!(end > 0, "Unsupported markup or interpolation");
                let (text, tail) = self.rest.split_at(end);
                self.rest = tail;
                Item::Text(text.into())
            };
            items.push(item);
        }
        Ok(items)
    }
}

/// Collect token locations only on demand and only after compiling the full draft.
pub(super) fn state_fields(p: &crate::TwinePassage, story: &Story) -> Result<Vec<StateField>> {
    let mut fields = Vec::new();
    if p.is_initialization_for(crate::TwineFormat::SugarCube2373) {
        let mut rest = p.body.trim();
        while !rest.is_empty() {
            let statement = mac(&mut rest)?;
            let (_, effect) = assignment(statement, None)?;
            if !matches!(effect, Effect::Set(_, Scalar::Inventory(_))) {
                fields.push(StateField::assignment(&p.body, statement, &effect, None)?);
            }
            rest = rest.trim_start();
        }
    } else if p.is_playable_for(crate::TwineFormat::SugarCube2373) {
        let names = story.passages.keys().map(String::as_str).collect();
        let mut budget = ITEM_LIMIT;
        parse_body(
            p,
            &story.initial,
            &names,
            &mut budget,
            None,
            Some(&mut fields),
        )?;
    }
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGINAL: &str = include_str!("../../tests/fixtures/sugarcube-roundtrip.twee");
    const INVENTORY: &str = include_str!("../../tests/fixtures/sugarcube-inventory.twee");

    #[test]
    fn inventory_count_is_a_read_only_scalar() -> Result<()> {
        for expr in [
            "$bag",
            "$coins.length",
            "$missing.length",
            "$bag.length.length",
            "$bag.length()",
            "$bag[$coins]",
            "$bag.length + 1",
        ] {
            for fragment in [
                format!("<<print {expr}>>"),
                format!("<<if {expr} >= 1>>yes<</if>>"),
            ] {
                let source = TwineSource::parse(&INVENTORY.replace("<<print $coins>>", &fragment))?;
                assert!(source.sugarcube().is_err(), "{fragment}");
                assert!(!source.passage_issues(false).is_empty(), "{fragment}");
            }
        }
        for fragment in [
            "<<set $bag.length to 1>>",
            "<<if !$bag.length >= 1>>yes<</if>>",
            "<<if $bag.length >= $coins>>yes<</if>>",
        ] {
            let source = TwineSource::parse(&INVENTORY.replace("<<print $coins>>", fragment))?;
            assert!(source.sugarcube().is_err(), "{fragment}");
        }
        Ok(())
    }

    #[test]
    fn inventory_limits_and_scalar_forms_are_checked() -> Result<()> {
        let extra: String = (0..65)
            .map(|i| format!("<<if $bag.includes(\"item{i}\")>>x<</if>>"))
            .collect();
        let oversized = INVENTORY.replace(
            "<<if $bag.includes(\"key\")>>",
            &format!("{extra}<<if $bag.includes(\"key\")>>"),
        );
        let source = TwineSource::parse(&oversized)?;
        assert!(source.sugarcube().is_err());
        assert!(
            source
                .passage_issues(false)
                .iter()
                .any(|i| i.message.contains("64 distinct"))
        );

        let source = TwineSource::parse(INVENTORY)?;
        let form = source.state_form("StoryInit", &BTreeMap::new())?;
        assert_eq!(form.counters(), &["coins"]);
        assert!(form.flags().is_empty());
        assert_eq!(form.fields().len(), 1);
        let gate = source.state_form("Gate", &BTreeMap::new())?;
        assert!(gate.fields().iter().all(|f| !f.label.contains("bag")));
        assert!(!gate.fields().is_empty());
        for invalid in [
            "$bag.includes($key)",
            "$bag.includes(\"key\", \"other\")",
            "$bag.includes(\"bad key\")",
            "$coins.includes(\"key\")",
            "$missing.includes(\"key\")",
        ] {
            let text = INVENTORY.replace("$bag.includes(\"key\")", invalid);
            let source = TwineSource::parse(&text)?;
            assert!(source.sugarcube().is_err(), "{invalid}");
            assert!(!source.passage_issues(false).is_empty(), "{invalid}");
        }
        Ok(())
    }

    #[test]
    fn inline_images_are_inert_and_only_standalone_tokens_escape_wiki_checks() -> Result<()> {
        // This valid PNG's base64 contains a wiki italic marker.
        let image = "[img[data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4//A/AAXCAuAs2RfGAAAAAElFTkSuQmCC]]";
        let text = "A lantern shines from the far side of the harbour.";
        let input = ORIGINAL.replace(text, &format!("{image}\n{text}"));
        let source = TwineSource::parse(&input)?;
        let quay = source.passages().iter().find(|p| p.name == "Quay").unwrap();
        for nested in [
            "[[img[art/a.png]]",
            "[[label->[img[art/a.png]]]]",
            "<<include \"[img[art/a.png]]\">>",
        ] {
            assert!(unsupported_wiki(quay, nested), "accepted {nested}");
        }
        let story = source.sugarcube()?;
        let page = story.player().page();
        assert!(page.prose.contains(text));
        assert!(!page.prose.contains("base64"));
        assert!(page.choices.iter().any(|c| c == "Search the wreck"));
        assert_eq!(source.original(), input);
        for bad in [
            "[img[../outside.png]]",
            "[img[.hidden.png]]",
            "[img[art/a.svg]]",
            "[img[art/a.png][Gate]]",
            "[img[$image]]",
            "[img[art/a.png]",
            "[[label->[img[art/a.png]]]]",
            "<<print \"[img[art/a.png]]\">>",
            "//[img[art/a.png]]//",
        ] {
            let input = ORIGINAL.replace(text, &format!("{bad}\n{text}"));
            assert!(
                TwineSource::parse(&input)?.sugarcube().is_err(),
                "accepted {bad}"
            );
        }
        let init = ORIGINAL.replace(
            "<<set $key to false>>",
            "[img[art/a.png]]\n<<set $key to false>>",
        );
        assert!(TwineSource::parse(&init)?.sugarcube().is_err());
        Ok(())
    }
}
