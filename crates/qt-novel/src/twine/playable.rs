//! Emit Twine 2 story data into the bundled format. Never evaluate a format
//! script or reuse the surrounding HTML from an imported game.
use super::source::TwineSource;
use crate::{TwineFormat, publish::xml};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{collections::BTreeMap, fmt::Write, path::Path};

const FORMAT: &str = include_str!("../../vendor/sugarcube-2.37.3/format.js");
const LICENSE: &str = include_str!("../../vendor/sugarcube-2.37.3/LICENSE");

impl TwineSource {
    /// Like export_edited, call under the project book lock.
    pub fn export_sugarcube_html(
        &self,
        source: &Path,
        destination: &Path,
        edits: &BTreeMap<String, String>,
    ) -> Result<()> {
        let html = self.sugarcube_player_html(source, edits, None)?;
        crate::package::new_edition(destination, "html", html.as_bytes())
    }

    pub fn export_themed_html(
        &self,
        source: &Path,
        destination: &Path,
        edits: &BTreeMap<String, String>,
        review: &crate::SugarCubeTheme,
    ) -> Result<()> {
        let html = self.sugarcube_player_html(source, edits, Some(review))?;
        crate::package::new_edition(destination, "html", html.as_bytes())
    }

    /// Both publication and temporary players consume these exact bytes.
    pub fn sugarcube_player_html(
        &self,
        source: &Path,
        edits: &BTreeMap<String, String>,
        review: Option<&crate::SugarCubeTheme>,
    ) -> Result<String> {
        ensure!(
            self.format() == crate::TwineFormat::SugarCube2373,
            "Expected SugarCube 2.37.3"
        );
        let mut draft = self.edited_twee(edits)?;
        let css = if let Some(theme) = review {
            ensure!(
                draft.theme(Some(source))? == *theme,
                "Story or PNG changed. Review the theme again."
            );
            for passage in &mut draft.passages {
                if let Some(body) = theme.images.get(&passage.name) {
                    passage.body.clone_from(body);
                }
            }
            theme.css.as_str()
        } else {
            ensure!(
                !draft.needs_sugarcube_review(&BTreeMap::new()),
                "Review the stylesheet and PNGs before exporting."
            );
            ""
        };
        let html = draft.playable_html(css)?;
        ensure!(
            self.matches_disk(source)?,
            "Source changed on disk. Use Reimport changes before exporting."
        );
        Ok(html)
    }

    fn playable_html(&self, css: &str) -> Result<String> {
        let json = FORMAT
            .strip_prefix("window.storyFormat(")
            .and_then(|s| s.strip_suffix(");"))
            .context("Missing SugarCube template")?;
        let format: Value = serde_json::from_str(json)?;
        ensure!(
            format["name"] == "SugarCube" && format["version"] == "2.37.3",
            "Unexpected story format"
        );
        let template = format["source"].as_str().context("Missing player")?;
        // Split before inserting any author text. The title occurs in two
        // different contexts. SugarCube decodes entities in generateName.
        let (head, rest) = template
            .split_once("{{STORY_NAME}}")
            .context("Missing HTML title")?;
        let (body, script) = rest
            .split_once("{{STORY_DATA}}")
            .context("Missing story slot")?;
        let (before, after) = script
            .split_once("\"{{STORY_NAME}}\"")
            .context("Missing runtime title")?;
        let title = xml(self.title());
        let js_title = serde_json::to_string(&title)?;
        let mut out = format!("{head}{title}{body}<!--\n{LICENSE}\n-->\n");
        self.write_story_data(&mut out, css, None, false)?;
        write!(out, "{before}{js_title}{after}")?;
        ensure!(
            out.len() <= 16 * 1024 * 1024,
            "Published HTML exceeds the 16 MiB reimport limit"
        );
        Ok(out)
    }

    fn write_story_data(
        &self,
        out: &mut String,
        css: &str,
        test: Option<&str>,
        inspect: bool,
    ) -> Result<()> {
        let harlowe = self.format() == TwineFormat::Harlowe339;
        let (name, version) = if harlowe {
            ("Harlowe", "3.3.9")
        } else {
            ("SugarCube", "2.37.3")
        };
        let options = if test.is_some() { "debug" } else { "" };
        let include = |p: &&crate::TwinePassage| !p.is_stylesheet() && !(harlowe && p.is_script());
        let meta = self.metadata();
        let start = test.or_else(|| meta["start"].as_str()).unwrap_or("Start");
        if !harlowe {
            ensure!(
                self.passages()
                    .iter()
                    .any(|p| p.name == start && p.is_playable_for(TwineFormat::SugarCube2373)),
                "Choose a playable starting passage"
            );
        }
        let pid = self
            .passages()
            .iter()
            .filter(include)
            .position(|p| p.name == start)
            .context("Unknown start")?
            + 1;
        let zoom = meta["zoom"]
            .as_number()
            .map(ToString::to_string)
            .unwrap_or_else(|| "1".into());
        write!(
            out,
            r#"<tw-storydata name="{}" startnode="{pid}" creator="QT" creator-version="{}" format="{name}" format-version="{version}" ifid="{}" options="{options}" tags="{}" zoom="{zoom}" hidden><style role="stylesheet" id="twine-user-stylesheet" type="text/twine-css">{css}</style>"#,
            xml(self.title()),
            env!("CARGO_PKG_VERSION"),
            xml(meta["ifid"].as_str().context("Missing IFID")?),
            xml(if harlowe {
                meta["tags"].as_str().unwrap_or_default()
            } else {
                ""
            })
        )?;
        if inspect {
            out.push_str(r#"<script role="script" type="text/twine-javascript">window.__qtVisit=()=>({passage:State.passage,variables:State.variables,history:State.history(),past:State.pastLength});</script>"#);
        }
        let mut scripts = self
            .passages()
            .iter()
            .filter(|p| harlowe && p.is_script())
            .peekable();
        if scripts.peek().is_none() {
            out.push_str(r#"<script role="script" id="twine-user-script" type="text/twine-javascript"></script>"#);
        }
        for (index, script) in scripts.enumerate() {
            ensure!(
                !script.body.to_ascii_lowercase().contains("</script"),
                "A script contains an HTML closing tag. Escape it before publishing."
            );
            write!(
                out,
                r#"<script role="script" id="twine-user-script-{index}" type="text/twine-javascript">{}</script>"#,
                script.body
            )?;
        }
        if let Some(colors) = meta["tag-colors"].as_object() {
            for (name, color) in colors {
                write!(
                    out,
                    r#"<tw-tag name="{}" color="{}"></tw-tag>"#,
                    xml(name),
                    xml(color.as_str().context("Invalid tag color")?)
                )?;
            }
        }
        for (index, p) in self.passages().iter().filter(include).enumerate() {
            let position = p.metadata["position"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{},{}", index % 5 * 150, index / 5 * 150));
            write!(
                out,
                r#"<tw-passagedata pid="{}" name="{}" tags="{}" position="{}" size="{}">{}</tw-passagedata>"#,
                index + 1,
                xml(&p.name),
                xml(&p.tags.join(" ")),
                xml(&position),
                xml(p.metadata["size"].as_str().unwrap_or("100,100")),
                xml(&p.body)
            )?;
        }
        out.push_str("</tw-storydata>");
        Ok(())
    }
}

#[test]
fn stock_sugarcube_format_is_pinned() {
    use sha2::{Digest, Sha256};
    assert_eq!(
        format!("{:x}", Sha256::digest(FORMAT.as_bytes())),
        "64ccdac806a162d250273aba3c39aee85765fedab4cf70e6176154a8c34b8820"
    );
}

const HARLOWE: &str = include_str!("../../vendor/harlowe-3.3.9/source.html");

#[derive(PartialEq, Eq)]
pub struct HarloweReview {
    theme: crate::SugarCubeTheme,
    scripts: Vec<String>,
    dependencies: Vec<String>,
}

impl HarloweReview {
    /// Validate file drift for the frozen story after the full launch review.
    pub fn check_playback_files(&self, source: &TwineSource, path: &Path) -> Result<()> {
        self.theme.check_playback_files(source, path)
    }

    pub(crate) fn asset_fingerprint(&self) -> Result<String> {
        self.theme.asset_fingerprint()
    }

    pub fn scripts(&self) -> &[String] {
        &self.scripts
    }
    pub fn dependencies(&self) -> &[String] {
        &self.dependencies
    }
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.theme.files()
    }
}

impl TwineSource {
    fn prepare_harlowe(
        &self,
        source: &Path,
        edits: &BTreeMap<String, String>,
    ) -> Result<(Self, HarloweReview)> {
        ensure!(
            self.format() == TwineFormat::Harlowe339,
            "Expected Harlowe 3.3.9"
        );
        ensure!(
            self.matches_disk(source)?,
            "Source changed on disk. Reimport before continuing."
        );
        let mut draft = self.edited_twee(edits)?;
        let theme = draft.harlowe_media(source)?;
        let mut scripts = vec![];
        let mut dependencies = std::collections::BTreeSet::new();
        let urls =
            regex::Regex::new(r#"(?i)(?:https?://|file:|(?:src|href)\s*=\s*["']?)[^\s"'<>)]+"#)?;
        for p in draft.passages() {
            if p.is_script() {
                ensure!(
                    !p.is_stylesheet(),
                    "Use separate script and stylesheet passages"
                );
                scripts.push(p.name.clone());
            }
            for found in urls.find_iter(&p.body) {
                if found.as_str().contains("data:") {
                    continue;
                }
                ensure!(
                    dependencies.len() < 512,
                    "Too many external references to review"
                );
                dependencies.insert(found.as_str().chars().take(240).collect());
            }
        }
        Ok((
            draft,
            HarloweReview {
                theme,
                scripts,
                dependencies: dependencies.into_iter().collect(),
            },
        ))
    }

    pub fn review_harlowe(
        &self,
        source: &Path,
        edits: &BTreeMap<String, String>,
    ) -> Result<HarloweReview> {
        self.prepare_harlowe(source, edits)
            .map(|(_, review)| review)
    }

    fn render_harlowe(
        &self,
        source: &Path,
        edits: &BTreeMap<String, String>,
        review: &HarloweReview,
        test: Option<&str>,
        inspect: bool,
    ) -> Result<String> {
        let (draft, current) = self.prepare_harlowe(source, edits)?;
        ensure!(review == &current, "Story or assets changed. Review again.");
        let (head, tail) = HARLOWE
            .split_once("{{STORY_DATA}}")
            .context("Missing Harlowe story slot")?;
        let mut html = head.replace("{{STORY_NAME}}", &xml(draft.title()));
        draft.write_story_data(&mut html, &current.theme.css, test, inspect)?;
        html.push_str(tail);
        ensure!(
            html.len() <= 16 * 1024 * 1024,
            "Published HTML exceeds the 16 MiB reimport limit"
        );
        Ok(html)
    }

    /// The inspection probe exists only in the disposable browser.
    pub fn harlowe_player_html(
        &self,
        source: &Path,
        edits: &BTreeMap<String, String>,
        review: &HarloweReview,
        test: Option<&str>,
    ) -> Result<String> {
        self.render_harlowe(source, edits, review, test, true)
    }

    pub fn export_harlowe_html(
        &self,
        source: &Path,
        destination: &Path,
        edits: &BTreeMap<String, String>,
        review: &HarloweReview,
    ) -> Result<()> {
        let html = self.render_harlowe(source, edits, review, None, false)?;
        crate::package::new_edition(destination, "html", html.as_bytes())
    }
}

#[test]
fn harlowe_template_is_the_stock_runtime() {
    assert_eq!(
        crate::writer_profile::digest(HARLOWE),
        "6c1d225bd64d6da6f279aeb29dfc1a8bfd5590f780fec9ec9f7b7825e09c319c"
    );
}
