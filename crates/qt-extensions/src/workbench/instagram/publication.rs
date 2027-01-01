//! Host publication state machine. The package has no network access.
//! Only the host adapter may hold credentials or resolve staging locations.
use super::*;
use std::collections::BTreeSet;

pub mod staging;

#[cfg(any(test, all(feature = "publisher-loopback", debug_assertions)))]
mod fixture;
#[cfg(all(feature = "publisher-loopback", debug_assertions))]
pub use fixture::serve_fixture;
#[cfg(any(test, all(feature = "publisher-loopback", debug_assertions)))]
mod mock;
#[cfg(test)]
mod tests;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Account {
    pub id: String,
    pub username: String,
    pub professional: bool,
    pub publish: bool,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub struct Receipt {
    pub id: String,
    pub account: String,
    pub permalink: String,
    /// The adapter resolves published items back to their reviewed creation
    /// handles, in displayed order. Do not infer this from the upload order.
    pub children: Vec<String>,
    pub caption: String,
    pub alt: Option<Vec<String>>,
}

#[derive(PartialEq, Eq)]
pub enum Status {
    Processing,
    Ready,
    Expired,
    Published,
    Rejected,
}

const STAGING_TTL: u64 = 15 * 60;

// The temporary URL may contain a bearer signature. Never serialize or log it.
pub struct StagedPhoto {
    pub url: String,
    pub expires_at: u64,
}

fn unix_seconds() -> Result<u64> {
    Ok(std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs())
}

impl StagedPhoto {
    fn validate(&self, origin: &str) -> Result<()> {
        let location = reqwest::Url::parse(&self.url)
            .map_err(|_| anyhow::anyhow!("Invalid staged photo location"))?;
        ensure!(
            location.origin().ascii_serialization() == origin
                && location.username().is_empty()
                && location.password().is_none()
                && location.fragment().is_none()
                && location.path() != "/",
            "Unexpected staging location"
        );
        let now = unix_seconds()?;
        ensure!(
            self.expires_at > now && self.expires_at - now <= STAGING_TTL,
            "Invalid staging expiration"
        );
        Ok(())
    }
}

/// Host-only boundary. An implementation must bind all methods to the same
/// verified account, protect staging URLs and release them after processing.
pub trait Service {
    #[cfg(all(feature = "publisher-loopback", debug_assertions))]
    fn loopback_fixture(&self) -> bool {
        false
    }
    fn account(&self) -> Result<Account>;
    fn staging_origin(&self) -> &str;
    /// Enforce expiration on the staging server even if the host exits.
    fn stage(&self, key: &str, index: usize, jpeg: &[u8], ttl_secs: u64) -> Result<StagedPhoto>;
    /// Remove the staged derivative. Already absent or expired is success.
    fn retire(&self, key: &str) -> Result<()>;
    fn child(&self, url: &str, alt: &str) -> Result<String>;
    fn parent(&self, children: &[String], caption: &str) -> Result<String>;
    fn status(&self, container: &str) -> Result<Status>;
    fn publish(&self, parent: &str) -> Result<String>;
    fn resolve(&self, parent: &str) -> Result<Receipt>;
}
#[derive(Serialize, Deserialize)]
struct Job {
    #[serde(default = "main_campaign")]
    campaign: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project: Option<String>,
    version: u64,
    revision: String,
    generation: u64,
    digest: String,
    account: Account,
    staging: String,
    caption: String,
    alt: [String; 3],
    hashes: [String; 3],
    #[serde(default)]
    staged_until: [u64; 3],
    #[serde(default)]
    cleanup_pending: bool,
    children: Vec<String>,
    parent: Option<String>,
    attempted: bool,
    post: Option<String>,
    receipt: Option<Receipt>,
}

fn main_campaign() -> String {
    "main".into()
}

/// Local evidence from the saved publication job. No remote status is queried.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub username: String,
    pub revision: String,
    pub phase: String,
    pub post_id: Option<String>,
    pub superseded: bool,
    snapshot: String,
}

impl Job {
    fn staging_key(&self, index: usize) -> Result<String> {
        Ok(digest(&serde_json::to_vec(&(
            "qt-instagram-stage-v1",
            &self.project,
            &self.campaign,
            self.version,
            &self.revision,
            self.generation,
            &self.digest,
            &self.account.id,
            &self.staging,
            index,
            &self.hashes[index],
        ))?))
    }

    fn retire(&mut self, path: &Path, api: &dyn Service, index: usize) -> Result<()> {
        if self.staged_until[index] != 0 {
            api.retire(&self.staging_key(index)?)
                .map_err(|_| anyhow::anyhow!("Retry temporary photo cleanup"))?;
            self.staged_until[index] = 0;
            write(path, self)?;
        }
        Ok(())
    }

    fn retire_all(&mut self, path: &Path, api: &dyn Service) -> Result<()> {
        // Persist the intent before contacting the staging service, so a
        // failed or interrupted cleanup remains visible after restart.
        if !self.cleanup_pending && self.staged_until != [0; 3] {
            self.cleanup_pending = true;
            write(path, self)?;
        }
        // One unavailable object must not prevent retiring the other two.
        let mut result = Ok(());
        for index in 0..3 {
            result = result.and(self.retire(path, api, index));
        }
        if result.is_ok() && self.cleanup_pending {
            self.cleanup_pending = false;
            write(path, self)?;
        }
        result
    }

    fn validate(&self, campaign: &str, project: &str) -> Result<()> {
        let valid_id = |id: &str| {
            !id.trim().is_empty() && id.len() <= 1024 && !id.chars().any(char::is_control)
        };
        let hash = |s: &str| {
            s.len() == 64
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        };
        ensure!(
            self.campaign == campaign,
            "Publication belongs to another carousel"
        );
        ensure!(
            self.project
                .as_deref()
                .map_or(campaign == "main", |p| p == project),
            "Publication belongs to another project"
        );
        ensure!(
            self.version > 0
                && hash(&self.revision)
                && hash(&self.digest)
                && self.hashes.iter().all(|s| hash(s))
                && self.account.professional
                && self.account.publish
                && valid_id(&self.account.id)
                && valid_id(&self.account.username)
                && !self.staging.is_empty()
                && !self.caption.trim().is_empty()
                && self.alt.iter().all(|s| !s.trim().is_empty()),
            "Invalid saved publication review"
        );
        ensure!(
            self.children.len() <= 3
                && self.children.iter().all(|s| valid_id(s))
                && self.children.iter().collect::<BTreeSet<_>>().len() == self.children.len()
                && self.parent.as_deref().is_none_or(valid_id)
                && (self.parent.is_none() || self.children.len() == 3)
                && (!self.attempted || self.parent.is_some())
                && self.post.as_deref().is_none_or(valid_id)
                && (self.post.is_none() || self.attempted)
                && (self.receipt.is_none() || self.attempted),
            "Invalid saved publication containers"
        );
        if let Some(receipt) = &self.receipt {
            ensure!(
                valid_id(&receipt.id)
                    && self.post.as_ref().is_none_or(|id| id == &receipt.id)
                    && receipt.account == self.account.id
                    && receipt.caption == self.caption
                    && receipt.children == self.children
                    && receipt.children.len() == 3
                    && receipt
                        .alt
                        .as_ref()
                        .is_none_or(|alt| alt.as_slice() == self.alt)
                    && receipt.permalink.starts_with("https://"),
                "Published carousel differs from review"
            );
        }
        Ok(())
    }
}
pub struct Approval<'a> {
    pub version: u64,
    pub revision: &'a str,
    pub account: &'a Account,
    pub staging_origin: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Processing,
    Expired,
    Reconciling,
    Verified(Receipt),
}

/// Accept only a canonical origin; never persist credentials, paths or signed URLs.
fn valid_staging_origin(value: &str, allow_loopback: bool) -> bool {
    let Ok(url) = reqwest::Url::parse(value) else {
        return false;
    };
    let loopback = url
        .host_str()
        .and_then(|host| host.parse::<std::net::IpAddr>().ok())
        .is_some_and(|ip| ip.is_loopback());
    (url.scheme() == "https" || (allow_loopback && url.scheme() == "http" && loopback))
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none()
        && url.origin().ascii_serialization() == value
}

fn allow_fixture(api: &dyn Service) -> bool {
    #[cfg(all(feature = "publisher-loopback", debug_assertions))]
    {
        cfg!(test) || api.loopback_fixture()
    }
    #[cfg(not(all(feature = "publisher-loopback", debug_assertions)))]
    {
        let _ = api;
        cfg!(test)
    }
}

#[cfg(all(feature = "publisher-loopback", debug_assertions))]
pub fn connect_fixture() -> Result<std::sync::Arc<dyn Service + Send + Sync>> {
    ensure!(
        std::env::var("QT_PUBLISHER_LOOPBACK_ONLY").as_deref() == Ok("1"),
        "Local test mode is disabled"
    );
    let port = std::env::var("QT_CAROUSEL_TEST_PORT")?.parse::<u16>()?;
    ensure!(port != 0, "Missing local fixture port");
    Ok(std::sync::Arc::new(mock::Mock::remote(port)))
}

impl Binding {
    fn publication_project(root: &Path) -> Result<String> {
        Ok(digest(&serde_json::to_vec(&root.canonicalize()?)?))
    }

    fn validate_job(&self, root: &Path, job: &Job) -> Result<()> {
        job.validate(self.campaign_key(), &Self::publication_project(root)?)
    }

    fn publication_path(&self, m: &Manager) -> Result<PathBuf> {
        Ok(self.file(m)?.with_extension("publication.json"))
    }

    pub fn receipt(&self, m: &Manager, root: &Path) -> Result<Option<Receipt>> {
        let _locks = self.lease(m, root, true)?;
        let job = read::<Option<Job>>(&self.publication_path(m)?)?;
        if let Some(job) = &job {
            self.validate_job(root, job)?;
        }
        Ok(job.and_then(|job| job.receipt))
    }

    pub fn publication_progress(&self, m: &Manager, root: &Path) -> Result<Option<Progress>> {
        let _locks = self.lease(m, root, true)?;
        let Some(job) = read::<Option<Job>>(&self.publication_path(m)?)? else {
            return Ok(None);
        };
        self.validate_job(root, &job)?;
        let live: Record = read(&self.file(m)?)?;
        let superseded =
            live.version != job.version || live.reviewed.as_ref() != Some(&job.revision);
        if !superseded {
            ensure!(
                live.draft.caption == job.caption
                    && live.draft.cards.each_ref().map(|card| &card.alt) == job.alt.each_ref()
                    && live
                        .draft
                        .account
                        .strip_prefix('@')
                        .unwrap_or(&live.draft.account)
                        == job.account.username,
                "Saved publication differs from reviewed carousel"
            );
        }
        let phase = if job.receipt.is_some() {
            "Published"
        } else if job.attempted {
            "Reconciling"
        } else if job.parent.is_some() {
            "Processing"
        } else if job.cleanup_pending
            || job
                .staged_until
                .iter()
                .enumerate()
                .any(|(i, &until)| until != 0 && (superseded || i >= job.children.len()))
        {
            "Cleanup pending"
        } else if !job.children.is_empty() {
            "Preparing"
        } else {
            "Approved"
        };
        let snapshot = digest(&serde_json::to_vec(&(&job, &live))?);
        Ok(Some(Progress {
            username: job.account.username,
            revision: job.revision,
            phase: phase.into(),
            post_id: job.receipt.map(|receipt| receipt.id),
            superseded,
            snapshot,
        }))
    }

    fn approved_photos(
        &self,
        m: &Manager,
        root: &Path,
        version: u64,
        revision: &str,
    ) -> Result<Prepared> {
        let record = self.load(m, root)?;
        ensure!(
            record.version == version && record.reviewed.as_deref() == Some(revision),
            "Carousel approval is stale"
        );
        let photos = self.preview(m, root, &record.draft)?;
        ensure!(photos.revision() == revision, "Reviewed photos changed");
        Ok(photos)
    }

    /// Requires a final explicit decision including the displayed account
    /// and staging origin. The initial adapter only supports no disclosures.
    pub fn approve_publication(
        &self,
        m: &Manager,
        root: &Path,
        api: &dyn Service,
        approval: Approval<'_>,
    ) -> Result<()> {
        let path = self.publication_path(m)?;
        let _writer = m.lease(
            &format!("carousel-{}", digest(path.to_string_lossy().as_bytes())),
            false,
        )?;
        let prepared = self.approved_photos(m, root, approval.version, approval.revision)?;
        let account = api.account()?;
        ensure!(
            account == *approval.account
                && account.publish
                && account.professional
                && !account.id.trim().is_empty()
                && !account.username.trim().is_empty()
                && account.username
                    == prepared
                        .draft
                        .account
                        .strip_prefix('@')
                        .unwrap_or(&prepared.draft.account),
            "Check Instagram account and publishing permission"
        );
        ensure!(
            valid_staging_origin(approval.staging_origin, allow_fixture(api))
                && approval.staging_origin == api.staging_origin(),
            "Staging destination changed"
        );
        ensure!(
            prepared.draft.disclosure.eq_ignore_ascii_case("none"),
            "This connection cannot apply the requested disclosure"
        );
        let _locks = self.lease(m, root, false)?;
        let live: Record = read(&self.file(m)?)?;
        ensure!(
            live.version == approval.version && live.reviewed.as_deref() == Some(approval.revision),
            "Review changed"
        );
        if let Some(mut prior) = read::<Option<Job>>(&path)? {
            self.validate_job(root, &prior)?;
            ensure!(
                !prior.attempted && prior.version != live.version,
                "Existing publication must be reconciled"
            );
            // A changed package or staging destination cannot retire an old
            // key. The server's mandatory expiry still bounds that wait.
            let now = unix_seconds()?;
            if prior.staged_until.iter().any(|until| *until > now) {
                ensure!(
                    prior.generation == self.0.generation
                        && prior.digest == self.0.owner.digest
                        && prior.staging == api.staging_origin(),
                    "Clean up the previous staging job before replacing it"
                );
                prior.retire_all(&path, api)?;
            }
        }
        write(
            &path,
            &Job {
                campaign: self.campaign_key().into(),
                project: Some(Self::publication_project(root)?),
                version: live.version,
                revision: approval.revision.into(),
                generation: self.0.generation,
                digest: self.0.owner.digest.clone(),
                account,
                staging: approval.staging_origin.into(),
                caption: prepared.draft.caption.clone(),
                alt: prepared.draft.cards.each_ref().map(|c| c.alt.clone()),
                hashes: prepared.photos.each_ref().map(|p| digest(&p.jpeg)),
                staged_until: [0; 3],
                cleanup_pending: false,
                children: vec![],
                parent: None,
                attempted: false,
                post: None,
                receipt: None,
            },
        )
    }

    /// Retire temporary images for exactly the displayed cleanup job.
    /// This never creates containers, publishes, or continues the job.
    pub fn cleanup_displayed_publication(
        &self,
        m: &Manager,
        root: &Path,
        api: &dyn Service,
        expected: &Progress,
    ) -> Result<()> {
        let path = self.publication_path(m)?;
        let _writer = m.lease(
            &format!("carousel-{}", digest(path.to_string_lossy().as_bytes())),
            false,
        )?;
        let _locks = self.lease(m, root, true)?;
        let mut job = read::<Option<Job>>(&path)?.context("Missing publication")?;
        self.validate_job(root, &job)?;
        let live: Record = read(&self.file(m)?)?;
        ensure!(
            expected.snapshot == digest(&serde_json::to_vec(&(&job, &live))?),
            "Publication changed. Review the current status before continuing"
        );
        let superseded =
            live.version != job.version || live.reviewed.as_ref() != Some(&job.revision);
        ensure!(
            expected.phase == "Cleanup pending"
                && !job.attempted
                && job.parent.is_none()
                && job.receipt.is_none()
                && (job.cleanup_pending
                    || job
                        .staged_until
                        .iter()
                        .enumerate()
                        .any(|(i, until)| *until != 0 && (superseded || i >= job.children.len()))),
            "No displayed cleanup is pending"
        );
        ensure!(
            job.generation == self.0.generation && job.digest == self.0.owner.digest,
            "Instagram package changed"
        );
        ensure!(
            valid_staging_origin(&job.staging, allow_fixture(api))
                && api.staging_origin() == job.staging,
            "Reconnect the approved staging service for cleanup"
        );
        if superseded || job.cleanup_pending {
            job.retire_all(&path, api)
        } else {
            // Existing child containers may still be fetching their images.
            // Retire only unmatched handoffs from an interrupted staging step.
            let mut result = Ok(());
            for index in job.children.len()..3 {
                result = result.and(job.retire(&path, api, index));
            }
            result
        }
    }

    /// Execute only the publication state that was displayed to the author.
    pub fn run_displayed_publication(
        &self,
        m: &Manager,
        root: &Path,
        api: &dyn Service,
        expected: &Progress,
    ) -> Result<Outcome> {
        self.run_publication_inner(m, root, api, Some(expected))
    }

    #[cfg(test)]
    fn run_publication(&self, m: &Manager, root: &Path, api: &dyn Service) -> Result<Outcome> {
        self.run_publication_inner(m, root, api, None)
    }

    fn run_publication_inner(
        &self,
        m: &Manager,
        root: &Path,
        api: &dyn Service,
        expected: Option<&Progress>,
    ) -> Result<Outcome> {
        let path = self.publication_path(m)?;
        let _writer = m.lease(
            &format!("carousel-{}", digest(path.to_string_lossy().as_bytes())),
            false,
        )?;
        let mut job = read::<Option<Job>>(&path)?.context("Approve a reviewed carousel first")?;
        self.validate_job(root, &job)?;
        if let Some(expected) = expected {
            let _locks = self.lease(m, root, true)?;
            let live: Record = read(&self.file(m)?)?;
            ensure!(
                expected.snapshot == digest(&serde_json::to_vec(&(&job, &live))?),
                "Publication changed. Review the current status before continuing"
            );
        }
        ensure!(
            job.generation == self.0.generation && job.digest == self.0.owner.digest,
            "Instagram package changed"
        );
        if job.attempted {
            return self.reconcile(m, root, api, &path, job);
        }
        // A superseded draft may only remove its own temporary uploads. This
        // operation still needs the original package grant and staging origin.
        let cleanup = |job: &mut Job, index: Option<usize>| -> Result<()> {
            if job.staged_until == [0; 3] && !job.cleanup_pending {
                return Ok(());
            }
            let _locks = self.lease(m, root, true)?;
            ensure!(
                valid_staging_origin(&job.staging, allow_fixture(api))
                    && api.staging_origin() == job.staging,
                "Reconnect the approved staging service for cleanup"
            );
            match index {
                Some(i) => job.retire(&path, api, i),
                None => job.retire_all(&path, api),
            }
        };
        if job.cleanup_pending {
            cleanup(&mut job, None)?;
        }
        let prepared = match self.approved_photos(m, root, job.version, &job.revision) {
            Ok(photos) => photos,
            Err(error) => {
                cleanup(&mut job, None)?;
                return Err(error);
            }
        };
        let draft = prepared.draft();
        ensure!(
            valid_staging_origin(&job.staging, allow_fixture(api))
                && draft.account.strip_prefix('@').unwrap_or(&draft.account)
                    == job.account.username
                && draft.caption == job.caption
                && draft.cards.each_ref().map(|card| &card.alt) == job.alt.each_ref()
                && prepared.photos.each_ref().map(|photo| digest(&photo.jpeg)) == job.hashes,
            "Saved publication differs from reviewed carousel"
        );
        let check = |job: &Job| -> Result<_> {
            let locks = self.lease(m, root, true)?;
            let live: Record = read(&self.file(m)?)?;
            ensure!(
                live.version == job.version && live.reviewed.as_ref() == Some(&job.revision),
                "Carousel review expired"
            );
            ensure!(
                api.staging_origin() == job.staging && api.account()? == job.account,
                "Account or staging authority changed"
            );
            Ok(locks)
        };
        // Recovery after a crash between staging and saving a child ID.
        let next = job.children.len();
        if next < 3 && job.staged_until[next] != 0 {
            cleanup(&mut job, Some(next))?;
        }
        drop(check(&job)?);
        {
            while job.children.len() < 3 {
                let i = job.children.len();
                // Write intent before sending bytes. An interrupted handoff
                // must retire its old URL before acquiring another one.
                let photo = {
                    let _locks = check(&job)?;
                    job.staged_until[i] = unix_seconds()? + STAGING_TTL;
                    write(&path, &job)?;
                    api.stage(
                        &job.staging_key(i)?,
                        i,
                        prepared.jpeg(i).context("Missing approved photo")?,
                        STAGING_TTL,
                    )
                };
                let _locks = match check(&job) {
                    Ok(locks) => locks,
                    Err(error) => {
                        cleanup(&mut job, Some(i))?;
                        return Err(error);
                    }
                };
                let handoff = || -> Result<String> {
                    let photo =
                        photo.map_err(|_| anyhow::anyhow!("Temporary photo staging failed"))?;
                    photo.validate(&job.staging)?;
                    job.staged_until[i] = photo.expires_at;
                    let id = api
                        .child(&photo.url, &draft.cards[i].alt)
                        .map_err(|_| anyhow::anyhow!("Image container handoff failed"))?;
                    ensure!(
                        !id.trim().is_empty()
                            && id.len() <= 1024
                            && !id.chars().any(char::is_control)
                            && !job.children.contains(&id),
                        "Ambiguous child container"
                    );
                    Ok(id)
                };
                let id = match handoff() {
                    Ok(id) => id,
                    Err(error) => {
                        job.retire(&path, api, i)?;
                        return Err(error);
                    }
                };
                job.children.push(id);
                write(&path, &job)?;
            }
            for child in &job.children {
                match api.status(child)? {
                    Status::Ready => (),
                    Status::Processing => return Ok(Outcome::Processing),
                    Status::Expired if job.parent.is_none() => {
                        let _locks = check(&job)?;
                        job.retire_all(&path, api)?;
                        job.children.clear();
                        write(&path, &job)?;
                        return Ok(Outcome::Expired);
                    }
                    Status::Expired if job.parent.is_some() => break,
                    _ => {
                        let _locks = check(&job)?;
                        job.retire_all(&path, api)?;
                        anyhow::bail!("Check the rejected image container")
                    }
                }
            }
            if job.parent.is_none() {
                let _locks = check(&job)?;
                job.retire_all(&path, api)?;
                let parent = api.parent(&job.children, &draft.caption)?;
                ensure!(!parent.is_empty(), "Missing parent container");
                job.parent = Some(parent);
                write(&path, &job)?;
            }
        }
        let parent = job.parent.clone().context("Missing parent container")?;
        {
            match api.status(&parent)? {
                Status::Processing => return Ok(Outcome::Processing),
                Status::Expired => {
                    job.parent = None;
                    write(&path, &job)?;
                    return Ok(Outcome::Expired);
                }
                Status::Ready => {
                    // Recheck even same-path replacements during staging.
                    self.approved_photos(m, root, job.version, &job.revision)?;
                    let _locks = check(&job)?;
                    job.attempted = true;
                    write(&path, &job)?;
                    job.post = Some(api.publish(&parent)?);
                    self.validate_job(root, &job)?;
                    write(&path, &job)?;
                }
                Status::Published => {
                    job.attempted = true;
                    write(&path, &job)?;
                }
                Status::Rejected => anyhow::bail!("Parent container rejected"),
            }
        }
        self.reconcile(m, root, api, &path, job)
    }

    // A later edit can never authorize another write. It must also never
    // strand a post whose creation succeeded but whose response was lost.
    fn reconcile(
        &self,
        m: &Manager,
        root: &Path,
        api: &dyn Service,
        path: &Path,
        mut job: Job,
    ) -> Result<Outcome> {
        let _locks = self.lease(m, root, true)?;
        self.validate_job(root, &job)?;
        if let Some(receipt) = job.receipt {
            return Ok(Outcome::Verified(receipt));
        }
        let account = api.account()?;
        ensure!(
            account.id == job.account.id && api.staging_origin() == job.staging,
            "Connect the original account for reconciliation"
        );
        let parent = job
            .parent
            .as_deref()
            .context("Missing publication container")?;
        if api.status(parent)? != Status::Published {
            return Ok(Outcome::Reconciling);
        }
        let receipt = api.resolve(parent)?;
        ensure!(
            !receipt.id.is_empty()
                && job.post.as_ref().is_none_or(|id| id == &receipt.id)
                && receipt.account == job.account.id
                && receipt.caption == job.caption
                && receipt.children == job.children
                && receipt.children.iter().collect::<BTreeSet<_>>().len() == 3
                && receipt
                    .alt
                    .as_ref()
                    .is_none_or(|alt| alt.as_slice() == job.alt)
                && receipt.permalink.starts_with("https://"),
            "Published carousel differs from review"
        );
        job.receipt = Some(receipt.clone());
        self.validate_job(root, &job)?;
        write(path, &job)?;
        Ok(Outcome::Verified(receipt))
    }
}
