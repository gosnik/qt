//! SSH workspace transport. Each connection authenticates once, and SSH
//! channels carry independent commands and SFTP requests.

mod worker;

pub use worker::{WORKER_PROTOCOL, WorkerFrame, WorkerRequest};

use std::collections::VecDeque;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use russh::client::{self, Handle};
use russh::keys::{HashAlg, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{Channel, ChannelMsg, Sig};
use russh_sftp::client::SftpSession;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt as _;
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;

use crate::projects::PROJECT_FILE_MAX_BYTES;
use crate::prompt::{CONTEXT_FILE_NAMES, ContextFile};
use crate::tools::ProgressFn;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const CHANNEL_TIMEOUT: Duration = Duration::from_secs(20);
// OpenSSH defaults to ten simultaneous sessions per connection.
const MAX_CHANNELS: usize = 8;
const OUTPUT_LIMIT: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshConfig {
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    pub user: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_file: Option<PathBuf>,
}

fn default_port() -> u16 {
    22
}

impl SshConfig {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.host.is_empty()
                && !self.host.starts_with('-')
                && !self
                    .host
                    .chars()
                    .any(|c| c.is_control() || c.is_whitespace())
                && !self.host.contains(['/', '@', '[', ']', ',']),
            "Enter a hostname or IP address"
        );
        ensure!(self.port != 0, "Enter an SSH port from 1 to 65535");
        ensure!(
            !self.user.is_empty()
                && !self
                    .user
                    .chars()
                    .any(|c| c.is_control() || c.is_whitespace()),
            "Enter an SSH username"
        );
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshProject {
    pub config: SshConfig,
    pub folder: String,
}

impl SshProject {
    pub fn validate(&self) -> Result<()> {
        self.config.validate()?;
        ensure!(
            self.folder.starts_with('/') && !self.folder.contains('\0'),
            "Select an absolute folder on the SSH host"
        );
        Ok(())
    }
}

pub struct SshWorkspace {
    pub project: SshProject,
    pub connection: Arc<SshConnection>,
    context_file: RwLock<Option<ContextFile>>,
    worker: worker::WorkerSlot,
}

impl SshWorkspace {
    pub fn new(project: SshProject) -> Self {
        Self {
            connection: Arc::new(SshConnection::new(project.config.clone())),
            project,
            context_file: RwLock::new(None),
            worker: worker::WorkerSlot::default(),
        }
    }

    pub(crate) fn context_file(&self) -> Option<ContextFile> {
        self.context_file
            .read()
            .expect("remote context lock")
            .clone()
    }

    pub(crate) async fn refresh_context_file(&self) {
        if let Ok(result) = tokio::time::timeout(CONNECT_TIMEOUT, self.load_context_file()).await {
            match result {
                Ok(file) => *self.context_file.write().expect("remote context lock") = file,
                Err(error) => {
                    tracing::debug!("Could not load remote project instructions: {error:#}")
                }
            }
        }
    }

    async fn load_context_file(&self) -> Result<Option<ContextFile>> {
        let sftp = self.connection.sftp().await?;
        let root = canonical_folder(&sftp, &self.project.folder).await?;
        let prefix = format!("{}/", root.trim_end_matches('/'));
        for name in CONTEXT_FILE_NAMES {
            let path = format!("{prefix}{name}");
            let Ok(canonical) = sftp.canonicalize(&path).await else {
                continue;
            };
            if !canonical.as_bytes().starts_with(prefix.as_bytes()) {
                continue;
            }
            if !sftp
                .metadata(&canonical)
                .await
                .is_ok_and(|meta| meta.is_regular())
            {
                continue;
            }
            let file = sftp.open(canonical).await?;
            let mut bytes = Vec::new();
            file.take(PROJECT_FILE_MAX_BYTES as u64)
                .read_to_end(&mut bytes)
                .await?;
            let content = String::from_utf8_lossy(&bytes).into_owned();
            if !content.trim().is_empty() {
                return Ok(Some(ContextFile {
                    path: PathBuf::from(path),
                    content,
                }));
            }
        }
        Ok(None)
    }
}

pub struct RemoteFolders {
    pub path: String,
    pub directories: Vec<String>,
}

#[derive(Default)]
pub struct SshOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub status: u32,
    pub truncated: bool,
}

struct HostVerifier {
    host: String,
    port: u16,
    trusted_keys: Vec<PublicKey>,
}

impl client::Handler for HostVerifier {
    type Error = anyhow::Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else {
            bail!("SSH host certificates are unsupported. Configure a pinned host key.");
        };
        if self
            .trusted_keys
            .iter()
            .any(|known| known.key_data() == key.key_data())
        {
            return Ok(true);
        }
        let fingerprint = key.fingerprint(HashAlg::Sha256);
        if self.trusted_keys.is_empty() {
            bail!(
                "SSH host key for {}:{} is missing from ~/.ssh/known_hosts (fingerprint {fingerprint}). Verify the fingerprint before adding the host key.",
                self.host,
                self.port
            );
        }
        bail!(
            "SSH host key for {}:{} does not match ~/.ssh/known_hosts (received fingerprint {fingerprint})",
            self.host,
            self.port
        )
    }
}

pub struct SshConnection {
    config: SshConfig,
    session: Mutex<Option<Arc<Handle<HostVerifier>>>>,
    known_hosts: Option<PathBuf>,
    channels: Arc<Semaphore>,
}

pub(crate) struct SshFileChannel {
    session: SftpSession,
    _permit: OwnedSemaphorePermit,
}

impl Deref for SshFileChannel {
    type Target = SftpSession;

    fn deref(&self) -> &Self::Target {
        &self.session
    }
}

impl SshConnection {
    pub fn new(config: SshConfig) -> Self {
        Self {
            config,
            session: Mutex::new(None),
            known_hosts: dirs::home_dir().map(|home| home.join(".ssh").join("known_hosts")),
            channels: Arc::new(Semaphore::new(MAX_CHANNELS)),
        }
    }

    async fn session(&self) -> Result<Arc<Handle<HostVerifier>>> {
        let mut slot = self.session.lock().await;
        if let Some(session) = slot.as_ref().filter(|session| !session.is_closed()) {
            return Ok(session.clone());
        }
        let config = &self.config;
        config.validate()?;
        let session = tokio::time::timeout(CONNECT_TIMEOUT, self.connect())
            .await
            .context("SSH connection timed out")?
            .with_context(|| {
                format!(
                    "connecting to {}@{}:{}",
                    config.user, config.host, config.port
                )
            })?;
        let session = Arc::new(session);
        *slot = Some(session.clone());
        Ok(session)
    }

    async fn connect(&self) -> Result<Handle<HostVerifier>> {
        let config = &self.config;
        let known_hosts = self
            .known_hosts
            .as_ref()
            .context("could not locate ~/.ssh/known_hosts")?;
        let trusted_keys: Vec<PublicKey> =
            russh::keys::known_hosts::known_host_keys_path(&config.host, config.port, known_hosts)
                .context("reading ~/.ssh/known_hosts")?
                .into_iter()
                .map(|(_, key)| key)
                .collect();
        let mut preferred = russh::Preferred::default();
        let known_algorithm = |algorithm: &russh::keys::Algorithm| {
            trusted_keys.iter().any(|key| {
                key.algorithm() == *algorithm
                    || key.algorithm().is_rsa()
                        && matches!(algorithm, russh::keys::Algorithm::Rsa { .. })
            })
        };
        preferred
            .key
            .to_mut()
            .sort_by_key(|algorithm| !known_algorithm(algorithm));
        let ssh = Arc::new(client::Config {
            keepalive_interval: Some(Duration::from_secs(20)),
            preferred,
            ..Default::default()
        });
        let verifier = HostVerifier {
            host: config.host.clone(),
            port: config.port,
            trusted_keys,
        };
        let mut session =
            client::connect(ssh, (config.host.as_str(), config.port), verifier).await?;
        let rsa_hash = session
            .best_supported_rsa_hash()
            .await?
            .unwrap_or(Some(HashAlg::Sha256));

        if let Some(path) = &config.identity_file {
            let path = expand_home(path);
            let key = russh::keys::load_secret_key(&path, None).with_context(|| {
                format!(
                    "reading SSH identity {} (load encrypted keys into your SSH agent)",
                    path.display()
                )
            })?;
            let identity = PrivateKeyWithHashAlg::new(Arc::new(key), rsa_hash);
            ensure!(
                session
                    .authenticate_publickey(&config.user, identity)
                    .await?
                    .success(),
                "SSH authentication rejected the configured key"
            );
            return Ok(session);
        }

        #[cfg(unix)]
        let agent = russh::keys::agent::client::AgentClient::connect_env().await;
        #[cfg(windows)]
        let agent = russh::keys::agent::client::AgentClient::connect_named_pipe(
            r"\\.\pipe\openssh-ssh-agent",
        )
        .await;
        #[cfg(any(unix, windows))]
        if let Ok(mut agent) = agent
            && let Ok(identities) = agent.request_identities().await
        {
            for identity in identities {
                if session
                    .authenticate_publickey_with(
                        &config.user,
                        identity.public_key().into_owned(),
                        rsa_hash,
                        &mut agent,
                    )
                    .await
                    .is_ok_and(|result| result.success())
                {
                    return Ok(session);
                }
            }
        }

        if let Some(home) = dirs::home_dir() {
            for filename in ["id_ed25519", "id_ecdsa", "id_rsa"] {
                let path = home.join(".ssh").join(filename);
                if let Ok(key) = russh::keys::load_secret_key(&path, None)
                    && session
                        .authenticate_publickey(
                            &config.user,
                            PrivateKeyWithHashAlg::new(Arc::new(key), rsa_hash),
                        )
                        .await?
                        .success()
                {
                    return Ok(session);
                }
            }
        }
        bail!(
            "SSH authentication failed. Select a private key or load the key into your SSH agent."
        );
    }

    async fn channel(&self) -> Result<(Channel<client::Msg>, OwnedSemaphorePermit)> {
        let permit = self.channels.clone().acquire_owned().await?;
        let session = self.session().await?;
        let channel = tokio::time::timeout(CHANNEL_TIMEOUT, session.channel_open_session())
            .await
            .context("opening SSH channel timed out")?
            .context("opening SSH channel")?;
        Ok((channel, permit))
    }

    pub(crate) async fn sftp(&self) -> Result<SshFileChannel> {
        let (mut channel, permit) = self.channel().await?;
        tokio::time::timeout(CHANNEL_TIMEOUT, async {
            channel.request_subsystem(true, "sftp").await?;
            loop {
                match channel.wait().await {
                    Some(ChannelMsg::Success) => break,
                    Some(ChannelMsg::Failure | ChannelMsg::Close) | None => {
                        bail!("SSH server did not start the SFTP subsystem");
                    }
                    _ => {}
                }
            }
            Ok(SshFileChannel {
                session: SftpSession::new(channel.into_stream()).await?,
                _permit: permit,
            })
        })
        .await
        .context("starting SSH SFTP timed out")?
    }

    pub async fn list_folders(&self, folder: &str) -> Result<RemoteFolders> {
        let sftp = self.sftp().await?;
        let path = canonical_folder(&sftp, folder).await?;
        let entries = sftp.read_dir(&path).await?;
        let mut directories = Vec::new();
        for entry in entries {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']) {
                continue;
            }
            if entry.file_type().is_dir()
                || entry.file_type().is_symlink()
                    && sftp.metadata(entry.path()).await.is_ok_and(|m| m.is_dir())
            {
                directories.push(name);
            }
        }
        directories.sort_unstable();
        Ok(RemoteFolders { path, directories })
    }

    /// Resolve a typed path on the host and confirm it is a directory.
    pub async fn resolve_folder(&self, folder: &str) -> Result<String> {
        let sftp = self.sftp().await?;
        let path = canonical_folder(&sftp, folder).await?;
        ensure!(
            sftp.metadata(&path).await?.is_dir(),
            "{path} is not a remote directory"
        );
        Ok(path)
    }

    /// Run one command in its own exec channel. Never replay a command after
    /// an uncertain outcome. A later call can reconnect after a disconnect.
    pub async fn exec(
        &self,
        command: &str,
        cancel: &CancellationToken,
        timeout: Duration,
        progress: Option<ProgressFn>,
    ) -> Result<SshOutput> {
        self.exec_checked(command, cancel, timeout, progress, None)
            .await
    }

    /// Like [`Self::exec`], but revalidates an approved review immediately
    /// after the channel is ready and before sending the command.
    pub(crate) async fn exec_checked(
        &self,
        command: &str,
        cancel: &CancellationToken,
        timeout: Duration,
        progress: Option<ProgressFn>,
        approval: Option<&crate::decisions::Approval>,
    ) -> Result<SshOutput> {
        let deadline = tokio::time::sleep(timeout);
        tokio::pin!(deadline);
        let (mut channel, _permit) = tokio::select! {
            biased;
            _ = cancel.cancelled() => bail!("SSH command cancelled"),
            _ = &mut deadline => bail!("SSH command timed out"),
            result = self.channel() => result?,
        };
        if let Some(approval) = approval {
            approval.recheck()?;
        }
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(anyhow!("SSH command cancelled")),
            _ = &mut deadline => Err(anyhow!("SSH command timed out")),
            result = read_command(&mut channel, command, progress) => return result,
        };
        let _ = tokio::time::timeout(Duration::from_secs(1), async {
            channel.signal(Sig::TERM).await?;
            channel.close().await
        })
        .await;
        result
    }
}

async fn canonical_folder(sftp: &SftpSession, folder: &str) -> Result<String> {
    let folder = match folder {
        "" | "~" => ".",
        other => other.strip_prefix("~/").unwrap_or(other),
    };
    let path = sftp
        .canonicalize(folder)
        .await
        .with_context(|| format!("resolving remote folder {folder}"))?
        .into_string()
        .map_err(|_| anyhow!("Remote folder is not UTF-8"))?;
    ensure!(
        path.starts_with('/'),
        "SSH projects require a POSIX remote folder"
    );
    Ok(path)
}

async fn read_command(
    channel: &mut Channel<client::Msg>,
    command: &str,
    progress: Option<ProgressFn>,
) -> Result<SshOutput> {
    channel.exec(true, command.as_bytes()).await?;
    channel.eof().await?;
    let mut stdout = VecDeque::new();
    let mut stderr = VecDeque::new();
    let mut status = None;
    let mut signal = None;
    let mut truncated = false;
    loop {
        let (target, data) = match channel.wait().await {
            Some(ChannelMsg::Data { data }) => (&mut stdout, data),
            Some(ChannelMsg::ExtendedData { data, .. }) => (&mut stderr, data),
            Some(ChannelMsg::ExitStatus { exit_status }) => {
                status = Some(exit_status);
                continue;
            }
            Some(ChannelMsg::ExitSignal { signal_name, .. }) => {
                signal = Some(signal_name);
                continue;
            }
            Some(ChannelMsg::Failure) => {
                let _ = channel.close().await;
                bail!("SSH server rejected the command");
            }
            Some(ChannelMsg::Close) | None => break,
            _ => continue,
        };
        if let Some(progress) = &progress {
            target.extend(data.iter().copied());
            if target.len() > OUTPUT_LIMIT {
                truncated = true;
                target.drain(..target.len() - OUTPUT_LIMIT);
            }
            let start = target.len().saturating_sub(16 * 1024);
            let tail: Vec<_> = target.range(start..).copied().collect();
            progress(String::from_utf8_lossy(&tail).into_owned());
        } else {
            let remaining = OUTPUT_LIMIT - target.len();
            truncated |= data.len() > remaining;
            target.extend(data.iter().take(remaining).copied());
        }
    }
    if let Some(signal) = signal {
        bail!("SSH command terminated by {signal:?}");
    }
    Ok(SshOutput {
        stdout: stdout.into(),
        stderr: stderr.into(),
        status: status.context("SSH channel closed without a command exit status")?,
        truncated,
    })
}

fn expand_home(path: &Path) -> PathBuf {
    match (path.strip_prefix("~"), dirs::home_dir()) {
        (Ok(relative), Some(home)) => home.join(relative),
        _ => path.to_path_buf(),
    }
}

pub fn shell_quote(input: &str) -> String {
    format!("'{}'", input.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{MutationKind, MutationPolicy};
    use crate::{AgentHome, Engine};
    use russh::keys::PrivateKey;
    use russh::keys::ssh_key::{LineEnding, private::Ed25519Keypair};
    use russh::server::{self, Server as _};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::net::TcpListener;
    use tokio::sync::Barrier;

    #[derive(Clone)]
    struct TestServer {
        authentications: Arc<AtomicUsize>,
        commands_received: Arc<AtomicUsize>,
        commands_started: Arc<Barrier>,
    }

    impl server::Server for TestServer {
        type Handler = Self;

        fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self {
            self.clone()
        }
    }

    impl server::Handler for TestServer {
        type Error = russh::Error;

        async fn auth_publickey(
            &mut self,
            _: &str,
            _: server::VerifiedPublicKey<'_>,
        ) -> std::result::Result<server::Auth, Self::Error> {
            self.authentications.fetch_add(1, Ordering::Relaxed);
            Ok(server::Auth::Accept)
        }

        async fn channel_open_session(
            &mut self,
            _: Channel<server::Msg>,
            reply: server::ChannelOpenHandle,
            _: &mut server::Session,
        ) -> std::result::Result<(), Self::Error> {
            reply.accept().await;
            Ok(())
        }

        async fn exec_request(
            &mut self,
            channel: russh::ChannelId,
            command: &[u8],
            session: &mut server::Session,
        ) -> std::result::Result<(), Self::Error> {
            self.commands_received.fetch_add(1, Ordering::Relaxed);
            session.channel_success(channel)?;
            let started = self.commands_started.clone();
            let handle = session.handle();
            let output = command.to_vec();
            tokio::spawn(async move {
                started.wait().await;
                handle.data(channel, output).await.unwrap();
                handle.exit_status_request(channel, 0).await.unwrap();
                handle.close(channel).await.unwrap();
            });
            Ok(())
        }
    }

    fn fixture_key(seed: u8) -> PrivateKey {
        PrivateKey::new(Ed25519Keypair::from_seed(&[seed; 32]).into(), "").unwrap()
    }

    #[tokio::test]
    async fn concurrent_commands_share_one_authenticated_connection() {
        let files = tempfile::tempdir().unwrap();
        let identity_file = files.path().join("key");
        std::fs::write(
            &identity_file,
            fixture_key(1)
                .to_openssh(LineEnding::LF)
                .unwrap()
                .as_bytes(),
        )
        .unwrap();
        let socket = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = socket.local_addr().unwrap().port();
        let known_hosts = files.path().join("known_hosts");
        let host_key = fixture_key(2);
        let config = SshConfig {
            host: "127.0.0.1".into(),
            port,
            user: "fixture".into(),
            identity_file: Some(identity_file),
        };
        let authentications = Arc::new(AtomicUsize::new(0));
        let mut server = TestServer {
            authentications: authentications.clone(),
            commands_received: Arc::new(AtomicUsize::new(0)),
            commands_started: Arc::new(Barrier::new(2)),
        };
        let serving = tokio::spawn(async move {
            server
                .run_on_socket(
                    Arc::new(server::Config {
                        keys: vec![host_key],
                        ..Default::default()
                    }),
                    &socket,
                )
                .await
        });

        let mut connection = SshConnection::new(config);
        connection.known_hosts = Some(known_hosts.clone());
        let cancel = CancellationToken::new();
        let timeout = Duration::from_secs(5);
        let untrusted = connection.exec("ignored", &cancel, timeout, None).await;
        assert!(untrusted.is_err());
        assert_eq!(authentications.load(Ordering::Relaxed), 0);

        russh::keys::known_hosts::learn_known_hosts_path(
            "127.0.0.1",
            port,
            fixture_key(2).public_key(),
            &known_hosts,
        )
        .unwrap();
        let (first, second) = tokio::join!(
            connection.exec("one", &cancel, timeout, None),
            connection.exec("two", &cancel, timeout, None),
        );
        assert_eq!(first.unwrap().stdout, b"one");
        assert_eq!(second.unwrap().stdout, b"two");
        assert_eq!(authentications.load(Ordering::Relaxed), 1);
        serving.abort();
    }

    #[test]
    fn checked_exec_rechecks_authority_before_sending_command() {
        let files = tempfile::tempdir().unwrap();
        let identity_file = files.path().join("key");
        std::fs::write(
            &identity_file,
            fixture_key(3)
                .to_openssh(LineEnding::LF)
                .unwrap()
                .as_bytes(),
        )
        .unwrap();
        let known_hosts = files.path().join("known_hosts");
        let root = files.path().join("project");
        std::fs::create_dir(&root).unwrap();
        let engine = Engine::builder(AgentHome::new(files.path().join("home")), &root)
            .mutation_policy(MutationPolicy::Queue)
            .build()
            .unwrap();
        let conversation = engine.new_conversation(None);
        let session = conversation.session_id();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (connection, approval, commands_received, serving) = runtime.block_on(async {
            let socket = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            let port = socket.local_addr().unwrap().port();
            let commands_received = Arc::new(AtomicUsize::new(0));
            let mut server = TestServer {
                authentications: Arc::new(AtomicUsize::new(0)),
                commands_received: commands_received.clone(),
                commands_started: Arc::new(Barrier::new(1)),
            };
            let serving = tokio::spawn(async move {
                server
                    .run_on_socket(
                        Arc::new(server::Config {
                            keys: vec![fixture_key(4)],
                            ..Default::default()
                        }),
                        &socket,
                    )
                    .await
            });
            russh::keys::known_hosts::learn_known_hosts_path(
                "127.0.0.1",
                port,
                fixture_key(4).public_key(),
                &known_hosts,
            )
            .unwrap();
            engine.reviews().begin(&session, None, None);
            let queued = engine
                .tools()
                .execute(
                    "bash",
                    json!({"command": "echo should-not-run"}),
                    engine
                        .tool_environment(None)
                        .context(&root)
                        .with_session(Some(&session))
                        .with_call_id("call-1"),
                )
                .await;
            assert_eq!(
                queued.details.as_ref().unwrap()["status"],
                "pending_approval"
            );
            let id = queued.details.unwrap()["mutation_id"]
                .as_str()
                .unwrap()
                .to_string();
            let queue = engine.mutation_queue();
            let pending = queue.find(&id).unwrap();
            engine
                .reviews()
                .track(None, &root, queue, &session, None, &id)
                .unwrap();
            let approval = engine
                .reviews()
                .authorize(&conversation, &pending)
                .unwrap()
                .unwrap();
            queue
                .approve_for_session(&id, Some(&session), true)
                .unwrap();
            approval.commit(&id, "bash", MutationKind::Command).unwrap();
            conversation.set_tool_enabled("bash", false).unwrap();
            engine
                .reviews()
                .finish(&session, conversation.leaf_id().as_deref());

            let mut connection = SshConnection::new(SshConfig {
                host: "127.0.0.1".into(),
                port,
                user: "fixture".into(),
                identity_file: Some(identity_file),
            });
            connection.known_hosts = Some(known_hosts);
            (connection, approval, commands_received, serving)
        });
        let result = runtime.block_on(connection.exec_checked(
            "echo should-not-run",
            &CancellationToken::new(),
            Duration::from_secs(5),
            None,
            Some(&approval),
        ));
        let error = match result {
            Err(error) => error,
            Ok(_) => panic!("command dispatched after authority was revoked"),
        };
        assert!(
            error.to_string().contains("permissions changed"),
            "{error:#}"
        );
        assert_eq!(commands_received.load(Ordering::Relaxed), 0);
        let control = runtime.block_on(connection.exec(
            "echo control",
            &CancellationToken::new(),
            Duration::from_secs(5),
            None,
        ));
        assert_eq!(control.unwrap().stdout, b"echo control");
        assert_eq!(commands_received.load(Ordering::Relaxed), 1);
        serving.abort();
        drop(connection);
        drop(approval);
        drop(conversation);
        drop(runtime);
        drop(engine);
    }
}
