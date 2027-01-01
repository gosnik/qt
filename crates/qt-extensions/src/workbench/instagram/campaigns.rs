//! Project-local carousel queue. The original carousel remains the main slot.
use super::{Binding, Draft, Manager, Prepared, SurfaceKind, read, write};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

const MAIN: &str = "Main carousel";
const LIMIT: usize = 32;

pub struct Campaign {
    pub name: String,
    pub binding: Binding,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Slot {
    id: String,
    name: String,
}

fn validate_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && name.trim() == name
            && name.chars().count() <= 64
            && !name.chars().any(char::is_control),
        "Enter a carousel name of 1–64 characters"
    );
    Ok(())
}

impl Binding {
    pub fn campaign_key(&self) -> &str {
        self.1.as_deref().unwrap_or("main")
    }

    fn slots(&self, m: &Manager) -> Result<Vec<Slot>> {
        let slots: Vec<Slot> = read(
            &self
                .0
                .file(m, "instagram")?
                .with_extension("campaigns.json"),
        )?;
        ensure!(slots.len() < LIMIT, "Carousel queue exceeds limit");
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::from([MAIN.to_lowercase()]);
        for slot in &slots {
            validate_name(&slot.name)?;
            ensure!(
                slot.id.len() == 32
                    && slot
                        .id
                        .bytes()
                        .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
                    && ids.insert(&slot.id)
                    && names.insert(slot.name.to_lowercase()),
                "Invalid or duplicate carousel"
            );
        }
        Ok(slots)
    }

    pub(super) fn lease(
        &self,
        m: &Manager,
        root: &Path,
        shared: bool,
    ) -> Result<Vec<crate::workbench::WorkbenchLock>> {
        let locks = self.0.lease(m, root, shared, SurfaceKind::Instagram)?;
        if let Some(id) = &self.1 {
            ensure!(
                self.slots(m)?.iter().any(|slot| &slot.id == id),
                "Carousel no longer exists"
            );
        }
        Ok(locks)
    }

    pub(super) fn file(&self, m: &Manager) -> Result<PathBuf> {
        let base = self.0.file(m, "instagram")?;
        Ok(match &self.1 {
            None => base,
            Some(id) => base.with_extension("campaigns").join(format!("{id}.json")),
        })
    }

    pub(super) fn prepare(&self, root: &Path, draft: &Draft) -> Result<Prepared> {
        super::prepare_campaign(root, draft, self.1.as_deref())
    }

    pub fn campaigns(&self, m: &Manager, root: &Path) -> Result<Vec<Campaign>> {
        let _locks = self.lease(m, root, true)?;
        let mut campaigns = vec![Campaign {
            name: MAIN.into(),
            binding: Self(self.0.clone(), None),
        }];
        for slot in self.slots(m)? {
            campaigns.push(Campaign {
                name: slot.name,
                binding: Self(self.0.clone(), Some(slot.id)),
            });
        }
        Ok(campaigns)
    }

    pub fn add_campaign(&self, m: &Manager, root: &Path, name: &str) -> Result<Campaign> {
        let name = name.trim();
        validate_name(name)?;
        let _locks = self.lease(m, root, false)?;
        let mut slots = self.slots(m)?;
        ensure!(
            slots.len() + 1 < LIMIT,
            "Carousel queue is full (32 carousels)"
        );
        ensure!(
            name.to_lowercase() != MAIN.to_lowercase()
                && !slots
                    .iter()
                    .any(|slot| slot.name.to_lowercase() == name.to_lowercase()),
            "Choose a different carousel name"
        );
        let id = format!("{:032x}", rand::random::<u128>());
        ensure!(
            !slots.iter().any(|slot| slot.id == id),
            "Carousel ID already exists"
        );
        slots.push(Slot {
            id: id.clone(),
            name: name.into(),
        });
        let path = self
            .0
            .file(m, "instagram")?
            .with_extension("campaigns.json");
        ensure!(
            serde_json::to_vec_pretty(&slots)?.len() <= 512 * 1024,
            "Carousel queue is full"
        );
        write(&path, &slots).context("Save carousel queue")?;
        Ok(Campaign {
            name: name.into(),
            binding: Self(self.0.clone(), Some(id)),
        })
    }
}
