use base64::{Engine as _, engine::general_purpose::STANDARD};
use egui::{ColorImage, Context, Id, TextureHandle, Ui};
use qt_core::{
    images::{self, ImageFormat},
    message::ContentBlock,
    policy::WorkspacePolicy,
};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    path::{Component, Path, PathBuf},
    sync::{Mutex, OnceLock},
};

#[derive(Clone)]
struct Scope {
    session: String,
    root: PathBuf,
    policy: std::sync::Arc<WorkspacePolicy>,
    local: bool,
}
fn key() -> Id {
    Id::new("qt-transcript-media-scope")
}
fn attachment_key(session: &str) -> Id {
    Id::new(("qt-transcript-media-attachment", session))
}

pub(super) fn scope(ui: &Ui, conversation: &qt_core::Conversation) {
    let engine = conversation.engine();
    let scope = Scope {
        session: conversation.session_id(),
        root: engine.cwd().to_owned(),
        policy: engine.workspace_policy(),
        local: engine.ssh_workspace().is_none() && engine.workspace_profile().is_none(),
    };
    ui.ctx().data_mut(|d| d.insert_temp(key(), scope));
}

pub(in crate::chat) fn take_attachment(ctx: &Context, session: &str) -> Option<ContentBlock> {
    ctx.data_mut(|d| {
        d.remove_temp::<Option<ContentBlock>>(attachment_key(session))
            .flatten()
    })
}

const MAX_ENCODED: usize = 7 * 1024 * 1024;
fn decode(data: &str, mime: &str) -> anyhow::Result<(Vec<u8>, ImageFormat)> {
    anyhow::ensure!(
        data.len() <= MAX_ENCODED,
        "Image exceeds the preview size limit"
    );
    let bytes = STANDARD.decode(data)?;
    let format =
        images::sniff_format(&bytes).ok_or_else(|| anyhow::anyhow!("Unsupported image"))?;
    anyhow::ensure!(
        ImageFormat::from_mime(mime) == Some(format),
        "Image format does not match its MIME type"
    );
    let meta = images::inspect(&bytes).ok_or_else(|| anyhow::anyhow!("Invalid image"))?;
    anyhow::ensure!(
        meta.width > 0
            && meta.height > 0
            && u64::from(meta.width) * u64::from(meta.height) <= 16_000_000,
        "Image dimensions exceed the preview limit"
    );
    Ok((bytes, format))
}

fn extension_matches(format: ImageFormat, path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match format {
        ImageFormat::Png => ext == "png",
        ImageFormat::Jpeg => matches!(ext.as_str(), "jpg" | "jpeg"),
        ImageFormat::Gif => ext == "gif",
        ImageFormat::Webp => ext == "webp",
        ImageFormat::Bmp => ext == "bmp",
    }
}

fn save(scope: &Scope, name: &str, bytes: &[u8], format: ImageFormat) -> anyhow::Result<()> {
    use std::io::Write as _;
    anyhow::ensure!(scope.local, "Saving requires a local project");
    let relative = Path::new(name.trim());
    anyhow::ensure!(
        !relative.as_os_str().is_empty()
            && relative
                .components()
                .all(|c| matches!(c, Component::Normal(_))),
        "Use a project-relative filename"
    );
    anyhow::ensure!(
        extension_matches(format, relative),
        "Use an extension matching the image format"
    );
    let path = scope.policy.check(&scope.root.join(relative))?;
    let root = scope.root.canonicalize()?;
    anyhow::ensure!(
        path.starts_with(root),
        "Image must be saved inside the project"
    );
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(bytes)?;
    Ok(())
}

fn copy(bytes: &[u8]) -> anyhow::Result<()> {
    static CLIPBOARD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);
    let image = image::load_from_memory(bytes)?.into_rgba8();
    let (width, height) = image.dimensions();
    let mut clipboard = CLIPBOARD
        .lock()
        .map_err(|_| anyhow::anyhow!("Clipboard unavailable"))?;
    if clipboard.is_none() {
        *clipboard = Some(arboard::Clipboard::new()?);
    }
    if let Some(clipboard) = clipboard.as_mut() {
        clipboard.set_image(arboard::ImageData {
            width: width as usize,
            height: height as usize,
            bytes: image.into_raw().into(),
        })?;
    }
    Ok(())
}

type Reply<T> = async_channel::Receiver<Result<T, String>>;
type Job = Box<dyn FnOnce() + Send>;

fn submit<T: Send + 'static>(
    job: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<Reply<T>, String> {
    static WORKER: OnceLock<std::sync::mpsc::SyncSender<Job>> = OnceLock::new();
    let sender = WORKER.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Job>(16);
        std::thread::spawn(move || {
            while let Ok(job) = rx.recv() {
                job();
            }
        });
        tx
    });
    let (tx, rx) = async_channel::bounded(1);
    sender
        .try_send(Box::new(move || {
            let _ = tx.try_send(job().map_err(|e| format!("{e:#}")));
        }))
        .map_err(|_| "Image worker busy. Try again.".to_string())?;
    Ok(rx)
}

#[derive(Clone)]
enum Preview {
    Loading(Reply<ColorImage>),
    Ready(TextureHandle),
    Failed(String),
}

#[derive(Clone)]
struct Cache(Vec<(u64, Preview, u64)>);

fn preview(data: String, mime: String) -> anyhow::Result<ColorImage> {
    let (bytes, _) = decode(&data, &mime)?;
    let image = image::load_from_memory(&bytes)?
        .thumbnail(1024, 1024)
        .into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Ok(ColorImage::from_rgba_unmultiplied(size, image.as_raw()))
}

pub(super) fn show(ui: &mut Ui, data: &str, mime: &str) {
    let mut hash = DefaultHasher::new();
    data.hash(&mut hash);
    mime.hash(&mut hash);
    let hash = hash.finish();
    ui.push_id(("image", hash), |ui| {
        let cache_id = Id::new("qt-transcript-image-cache");
        let mut cache: Cache = ui
            .ctx()
            .data_mut(|d| d.get_temp(cache_id))
            .unwrap_or(Cache(Vec::new()));
        let index = if let Some(index) = cache.0.iter().position(|(key, _, _)| *key == hash) {
            index
        } else {
            if data.len() > MAX_ENCODED {
                ui.weak("Image exceeds the preview size limit");
                return;
            }
            if cache.0.len() >= 64 {
                let frame = ui.ctx().cumulative_frame_nr();
                if let Some(index) = cache.0.iter().position(|(_, _, seen)| *seen != frame) {
                    cache.0.remove(index);
                } else {
                    ui.weak("Image preview limit reached");
                    return;
                }
            }
            let data = data.to_owned();
            let mime = mime.to_owned();
            let item = match submit(move || preview(data, mime)) {
                Ok(rx) => Preview::Loading(rx),
                Err(error) => {
                    ui.weak(error);
                    ui.ctx().request_repaint();
                    return;
                }
            };
            cache.0.push((hash, item, ui.ctx().cumulative_frame_nr()));
            cache.0.len() - 1
        };
        cache.0[index].2 = ui.ctx().cumulative_frame_nr();
        if let Preview::Loading(rx) = &cache.0[index].1 {
            let next = match rx.try_recv() {
                Ok(Ok(pixels)) => Some(Preview::Ready(ui.ctx().load_texture(
                    "transcript image",
                    pixels,
                    Default::default(),
                ))),
                Ok(Err(error)) => Some(Preview::Failed(error)),
                Err(async_channel::TryRecvError::Closed) => {
                    Some(Preview::Failed("Image worker stopped".into()))
                }
                Err(async_channel::TryRecvError::Empty) => {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(50));
                    None
                }
            };
            if let Some(next) = next {
                cache.0[index].1 = next;
            }
        }
        let item = cache.0[index].1.clone();
        ui.ctx().data_mut(|d| d.insert_temp(cache_id, cache));
        let texture = match item {
            Preview::Loading(_) => {
                ui.spinner();
                return;
            }
            Preview::Failed(error) => {
                ui.weak(error);
                return;
            }
            Preview::Ready(texture) => texture,
        };
        let size = texture.size_vec2();
        let scale = (ui.available_width() / size.x).min(320. / size.y).min(1.);
        ui.image((texture.id(), size * scale));
        let scope: Option<Scope> = ui.ctx().data_mut(|d| d.get_temp(key()));
        let status_id = ui.id().with("status");
        let job_id = ui.id().with("job");
        let pending: Option<Reply<String>> = ui.ctx().data_mut(|d| d.get_temp(job_id));
        if let Some(rx) = pending {
            match rx.try_recv() {
                Ok(result) => {
                    ui.ctx().data_mut(|d| {
                        d.remove::<Reply<String>>(job_id);
                        d.insert_temp(status_id, result.unwrap_or_else(|e| e));
                    });
                }
                Err(async_channel::TryRecvError::Closed) => {
                    ui.ctx().data_mut(|d| {
                        d.remove::<Reply<String>>(job_id);
                        d.insert_temp(status_id, "Image worker stopped".to_string());
                    });
                }
                Err(async_channel::TryRecvError::Empty) => ui
                    .ctx()
                    .request_repaint_after(std::time::Duration::from_millis(50)),
            }
        }
        let busy = ui
            .ctx()
            .data_mut(|d| d.get_temp::<Reply<String>>(job_id))
            .is_some();
        let queue =
            |ui: &Ui, job: Box<dyn FnOnce() -> anyhow::Result<String> + Send>| match submit(job) {
                Ok(rx) => {
                    ui.ctx().data_mut(|d| d.insert_temp(job_id, rx));
                    ui.ctx().request_repaint();
                }
                Err(error) => {
                    ui.ctx().data_mut(|d| d.insert_temp(status_id, error));
                }
            };
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new("Copy image").small())
                .clicked()
            {
                let data = data.to_owned();
                let mime = mime.to_owned();
                queue(
                    ui,
                    Box::new(move || {
                        let (bytes, _) = decode(&data, &mime)?;
                        copy(&bytes)?;
                        Ok("Copied image".into())
                    }),
                );
            }
            if let Some(scope) = &scope
                && scope.local
                && ui.small_button("Attach image").clicked()
            {
                // The preview already validated this payload. Deliver only to its conversation.
                let image = ContentBlock::Image {
                    data: data.into(),
                    mime_type: mime.into(),
                };
                ui.ctx()
                    .data_mut(|d| d.insert_temp(attachment_key(&scope.session), Some(image)));
            }
        });
        if let Some(scope) = scope.filter(|s| s.local) {
            let name_id = ui.id().with("filename");
            let mut name: String = ui
                .ctx()
                .data_mut(|d| d.get_temp(name_id))
                .unwrap_or_default();
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::TextEdit::singleline(&mut name).hint_text("New project image path"));
                if ui
                    .add_enabled(!busy, egui::Button::new("Save image").small())
                    .clicked()
                {
                    let data = data.to_owned();
                    let mime = mime.to_owned();
                    let name = name.clone();
                    queue(
                        ui,
                        Box::new(move || {
                            let (bytes, format) = decode(&data, &mime)?;
                            save(&scope, &name, &bytes, format)?;
                            Ok("Saved image".into())
                        }),
                    );
                }
            });
            ui.ctx().data_mut(|d| d.insert_temp(name_id, name));
        }
        if let Some(status) = ui.ctx().data_mut(|d| d.get_temp::<String>(status_id)) {
            ui.weak(status);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_mismatched_and_oversized_payloads() {
        assert!(decode("AAAA", "image/png").is_err());
        assert!(decode(&"A".repeat(MAX_ENCODED + 1), "image/png").is_err());
        assert!(extension_matches(
            ImageFormat::Jpeg,
            Path::new("picture.jpeg")
        ));
        assert!(!extension_matches(
            ImageFormat::Png,
            Path::new("picture.jpg")
        ));
    }
}
