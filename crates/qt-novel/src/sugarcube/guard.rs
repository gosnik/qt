//! Small conditional grammar shared by preview, route inspection and the
//! state editor. A disjunction of conjunctions gives "and" tighter binding.
use super::*;
use anyhow::bail;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comparison {
    Equal,
    Different,
    Less,
    AtMost,
    Greater,
    AtLeast,
}

impl Comparison {
    fn parse(op: &str) -> Result<Self> {
        Ok(match op {
            "is" | "==" | "===" | "eq" => Self::Equal,
            "isnot" | "!=" | "!==" | "neq" => Self::Different,
            "lt" | "<" => Self::Less,
            "lte" | "<=" => Self::AtMost,
            "gt" | ">" => Self::Greater,
            "gte" | ">=" => Self::AtLeast,
            _ => bail!("Unsupported comparison {op}"),
        })
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Equal => "equals",
            Self::Different => "differs from",
            Self::Less => "below",
            Self::AtMost => "at most",
            Self::Greater => "above",
            Self::AtLeast => "at least",
        }
    }
    fn test(self, v: i32, n: i32) -> bool {
        match self {
            Self::Equal => v == n,
            Self::Different => v != n,
            Self::Less => v < n,
            Self::AtMost => v <= n,
            Self::Greater => v > n,
            Self::AtLeast => v >= n,
        }
    }
}

enum Predicate {
    Flag(String, bool),
    Counter(String, Comparison, i32),
    Count(String, Comparison, i32),
    Contains(String, String, bool),
}

pub(super) struct Guard {
    pub(super) expression: String,
    groups: Vec<Vec<Predicate>>,
}

impl Guard {
    pub(super) fn parse(
        expr: &str,
        vars: &State,
        body: &str,
        mut fields: Option<&mut Vec<StateField>>,
        mut label: &str,
    ) -> Result<Self> {
        let mut tokens = expr.split_whitespace();
        let mut groups = Vec::new();
        let mut group = Vec::new();
        loop {
            let first = tokens.next().context("Missing condition")?;
            let (token, positive) = match first {
                "not" | "!" => (tokens.next().context("Missing flag after not")?, false),
                _ => first
                    .strip_prefix('!')
                    .map_or((first, true), |name| (name, false)),
            };
            let (predicate, number) = if token.contains(".includes(") {
                let (name, item) = parser::inventory_call(token, "includes")?;
                ensure!(
                    matches!(vars.get(name), Some(Scalar::Inventory(_))),
                    "Uninitialized or non-inventory variable"
                );
                (
                    Predicate::Contains(name.into(), item.into(), positive),
                    None,
                )
            } else {
                let name = parser::scalar_read(token, vars)?;
                match vars.get(name) {
                    Some(Scalar::Flag(_)) => (Predicate::Flag(name.to_owned(), positive), None),
                    Some(value @ (Scalar::Counter(_) | Scalar::Inventory(_))) if positive => {
                        let op = Comparison::parse(
                            tokens.next().context("Missing counter comparison")?,
                        )?;
                        let literal = tokens.next().context("Missing counter threshold")?;
                        let n = parser::integer(literal)?;
                        if matches!(value, Scalar::Inventory(_)) {
                            (Predicate::Count(name.into(), op, n), None)
                        } else {
                            (Predicate::Counter(name.to_owned(), op, n), Some(literal))
                        }
                    }
                    _ => bail!("Unsupported or uninitialized condition on {name}"),
                }
            };
            if let Some(out) = fields.as_deref_mut() {
                let value = match &predicate {
                    Predicate::Flag(name, true) => Some(StateValue::Requires(name.clone())),
                    Predicate::Flag(name, false) => Some(StateValue::Forbids(name.clone())),
                    Predicate::Counter(name, Comparison::AtLeast, n) => {
                        Some(StateValue::Minimum(name.clone(), *n))
                    }
                    Predicate::Counter(name, op, n) => {
                        Some(StateValue::Compare(name.clone(), *op, *n))
                    }
                    Predicate::Contains(..) | Predicate::Count(..) => None,
                };
                if let Some(value) = value {
                    out.push(StateField::condition(body, label, token, number, value)?);
                }
            }
            group.push(predicate);
            match tokens.next() {
                Some("and" | "&&") => label = "And",
                Some("or" | "||") => {
                    groups.push(std::mem::take(&mut group));
                    label = "Or";
                }
                None => break,
                Some(other) => bail!("Unsupported condition operator {other}"),
            }
        }
        groups.push(group);
        Ok(Self {
            expression: expr.to_owned(),
            groups,
        })
    }

    pub(super) fn allows(&self, vars: &State) -> bool {
        self.groups.iter().any(|group| {
            group.iter().all(|term| match term {
                Predicate::Flag(name, expected) => {
                    matches!(vars.get(name),Some(Scalar::Flag(value)) if value == expected)
                }
                Predicate::Counter(name, op, n) => {
                    matches!(vars.get(name),Some(Scalar::Counter(v)) if op.test(*v,*n))
                }
                Predicate::Count(name, op, n) => {
                    matches!(vars.get(name), Some(Scalar::Inventory(items)) if op.test(items.len() as i32, *n))
                }
                Predicate::Contains(name, item, expected) => {
                    matches!(vars.get(name), Some(Scalar::Inventory(items)) if items.contains(item) == *expected)
                }
            })
        })
    }

    pub(super) fn inventory_items(&self, names: &mut BTreeMap<String, BTreeSet<String>>) {
        for term in self.groups.iter().flatten() {
            if let Predicate::Contains(name, item, _) = term {
                names.entry(name.clone()).or_default().insert(item.clone());
            }
        }
    }
}
