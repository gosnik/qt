//! Private route fingerprints. The record contains no source or play transcript.
use super::*;
use crate::{HarloweReview, TwineFormat};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TwineRoutePin {
    pub revision: String,
    pub sequence: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TwineRouteEvidence {
    pub visit: usize,
    pub state: usize,
    pub span: [usize; 2],
    pub passage: String,
    pub quote: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TwineRouteRecord {
    pub pin: TwineRoutePin,
    pub evidence: Option<TwineRouteEvidence>,
}

/// Private, author-reviewed memory associated with one matched route passage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TwineRouteMemory {
    pub record: TwineRouteRecord,
    pub claim: Option<TwineRouteClaim>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TwineRouteClaim {
    pub property: String,
    pub value: String,
    pub approved: bool,
}

fn valid_claim(claim: &TwineRouteClaim) -> bool {
    [&claim.property, &claim.value].iter().all(|s| {
        !s.is_empty()
            && s.len() <= 1024
            && s.trim() == s.as_str()
            && !s.chars().any(char::is_control)
    }) && claim.property.len() <= 128
}

fn digest_valid(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_record(record: &TwineRouteRecord) -> bool {
    valid(&record.pin)
        && record.evidence.as_ref().is_none_or(|e| {
            e.visit < 64
                && e.state < 8
                && e.span[0] < e.span[1]
                && e.span[1] <= 65536
                && e.span[1] - e.span[0] <= 512
                && digest_valid(&e.passage)
                && digest_valid(&e.quote)
        })
}

fn valid(pin: &TwineRoutePin) -> bool {
    [&pin.revision, &pin.sequence].iter().all(|s| {
        s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

impl TwineDraft {
    pub fn route_revision(&self, review: &HarloweReview) -> Result<String> {
        ensure!(
            self.source.format() == TwineFormat::Harlowe339,
            "Expected Harlowe 3.3.9"
        );
        // Rebuild against the current disk and assets, checking the exact review.
        let html = self
            .source
            .harlowe_player_html(&self.path, &self.edits, review, None)?;
        let data = serde_json::to_vec(&(
            self.source.disk_revision,
            self.source.original(),
            &self.edits,
            crate::writer_profile::digest(&html),
            review.asset_fingerprint()?,
        ))?;
        Ok(format!("{:x}", Sha256::digest(data)))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PinRecord {
    version: u8,
    scope: String,
    pin: TwineRoutePin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    evidence: Option<TwineRouteEvidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    claim: Option<TwineRouteClaim>,
}

impl TwineRecovery {
    fn pin_path(&self, draft: &TwineDraft) -> Result<(PathBuf, String)> {
        ensure!(
            draft.source.format() == TwineFormat::Harlowe339,
            "Expected Harlowe 3.3.9"
        );
        let path = relative(draft.path.strip_prefix(&self.root)?)?.to_owned();
        let ifid = draft.source.metadata()["ifid"]
            .as_str()
            .context("Missing IFID")?
            .to_owned();
        let key = serde_json::to_vec(&(&self.project, &path, &ifid))?;
        let hash = format!("{:x}", Sha256::digest(key));
        let file = self
            .file
            .with_file_name(format!("{}.{}.route.json", self.project, hash));
        ensure_no_symlink_components(&file)?;
        Ok((file, hash))
    }

    pub fn route_pin(&self, draft: &TwineDraft) -> Result<Option<TwineRoutePin>> {
        Ok(self.route_record(draft)?.map(|record| record.pin))
    }

    pub fn route_record(&self, draft: &TwineDraft) -> Result<Option<TwineRouteRecord>> {
        Ok(self.route_memory(draft)?.map(|memory| memory.record))
    }

    pub fn route_memory(&self, draft: &TwineDraft) -> Result<Option<TwineRouteMemory>> {
        let (file, scope) = self.pin_path(draft)?;
        if !file.try_exists()? {
            return Ok(None);
        }
        ensure!(file.is_file(), "Invalid route pin file");
        let mut bytes = Vec::new();
        File::open(file)?.take(4097).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= 4096, "Oversized route pin");
        let record: PinRecord = serde_json::from_slice(&bytes)?;
        let value = TwineRouteRecord {
            pin: record.pin,
            evidence: record.evidence,
        };
        ensure!(
            (record.version == 1 && record.claim.is_none() || record.version == 2)
                && record.scope == scope
                && valid_record(&value)
                && record
                    .claim
                    .as_ref()
                    .is_none_or(|c| value.evidence.is_some() && valid_claim(c)),
            "Invalid route pin"
        );
        Ok(Some(TwineRouteMemory {
            record: value,
            claim: record.claim,
        }))
    }

    pub fn update_route_pin(
        &self,
        draft: &TwineDraft,
        expected: Option<&TwineRoutePin>,
        replacement: Option<&TwineRoutePin>,
    ) -> Result<()> {
        let old = expected.cloned().map(|pin| TwineRouteRecord {
            pin,
            evidence: None,
        });
        let new = replacement.cloned().map(|pin| TwineRouteRecord {
            pin,
            evidence: None,
        });
        self.update_route_record(draft, old.as_ref(), new.as_ref())
    }

    pub fn update_route_record(
        &self,
        draft: &TwineDraft,
        expected: Option<&TwineRouteRecord>,
        replacement: Option<&TwineRouteRecord>,
    ) -> Result<()> {
        // The recovery owns the exclusive project lease. Serialize calls within it too.
        let _guard = self
            .expected
            .lock()
            .map_err(|_| anyhow::anyhow!("Recovery lock unavailable"))?;
        let current = self.route_memory(draft)?;
        ensure!(
            current.as_ref().map(|m| &m.record) == expected
                && current.as_ref().is_none_or(|m| m.claim.is_none()),
            "Route pin changed. Reload before replacing it."
        );
        let (file, scope) = self.pin_path(draft)?;
        if let Some(record) = replacement {
            ensure!(valid_record(record), "Invalid route fingerprint");
            let bytes = serde_json::to_vec(&PinRecord {
                version: 1,
                scope,
                pin: record.pin.clone(),
                evidence: record.evidence.clone(),
                claim: None,
            })?;
            ensure!(bytes.len() <= 4096, "Oversized route pin");
            atomic_write(&file, &bytes)?;
        } else if file.try_exists()? {
            std::fs::remove_file(&file)?;
            sync_directory(file.parent().context("Missing route pin directory")?)?;
        }
        Ok(())
    }

    /// Compare and swap a private claim without changing the matched route.
    /// Stage a pending claim first, then approve that exact claim or remove it.
    pub fn update_route_memory(
        &self,
        draft: &TwineDraft,
        expected: Option<&TwineRouteMemory>,
        replacement: Option<&TwineRouteMemory>,
    ) -> Result<()> {
        let _guard = self
            .expected
            .lock()
            .map_err(|_| anyhow::anyhow!("Recovery lock unavailable"))?;
        let current = self.route_memory(draft)?;
        ensure!(
            current.as_ref() == expected,
            "Route memory changed. Reload before replacing it."
        );
        let old = current
            .as_ref()
            .context("Match a passage before reviewing memory.")?;
        let (file, scope) = self.pin_path(draft)?;
        if let Some(new) = replacement {
            ensure!(
                old.record == new.record && new.record.evidence.is_some(),
                "Route match changed."
            );
            match (&old.claim, &new.claim) {
                (None, Some(claim)) => ensure!(
                    !claim.approved && valid_claim(claim),
                    "Stage a valid pending claim first."
                ),
                (Some(before), Some(after)) => ensure!(
                    !before.approved
                        && after.approved
                        && before.property == after.property
                        && before.value == after.value
                        && valid_claim(after),
                    "Only the unchanged pending claim can be approved."
                ),
                (_, None) => {}
            }
            let bytes = serde_json::to_vec(&PinRecord {
                version: 2,
                scope,
                pin: new.record.pin.clone(),
                evidence: new.record.evidence.clone(),
                claim: new.claim.clone(),
            })?;
            ensure!(bytes.len() <= 4096, "Oversized route pin");
            atomic_write(&file, &bytes)?;
        } else {
            std::fs::remove_file(&file)?;
            sync_directory(file.parent().context("Missing route pin directory")?)?;
        }
        Ok(())
    }
}
