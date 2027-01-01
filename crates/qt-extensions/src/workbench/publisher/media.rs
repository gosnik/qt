//! Local media only. FFmpeg runs without a shell and with a bounded output,
//! restricted demuxers and protocols, and a wall-clock deadline.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Media {
    pub duration_ms: u64,
    pub video_hash: String,
    pub thumbnail_hash: Option<String>,
}

pub(super) use super::super::local_media::path;

pub(super) fn hash(path: &Path) -> Result<String> {
    let file = fs::File::open(path)?;
    ensure!(
        file.metadata()?.len() <= 8 * 1024 * 1024 * 1024,
        "Media exceeds size limit"
    );
    let mut hash = Sha256::new();
    let mut reader = file.take(8 * 1024 * 1024 * 1024 + 1);
    let mut buffer = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        ensure!(total <= 8 * 1024 * 1024 * 1024, "Media exceeds size limit");
        hash.update(&buffer[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn demuxer(path: &Path) -> Result<&'static str> {
    match path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("mp4" | "m4v" | "mov") => Ok("mov"),
        Some("webm" | "mkv") => Ok("matroska"),
        Some("png") => Ok("png_pipe"),
        Some("jpg" | "jpeg") => Ok("jpeg_pipe"),
        _ => anyhow::bail!("Unsupported media extension"),
    }
}

fn run(program: &str, args: &[std::ffi::OsString], limit: usize) -> Result<Vec<u8>> {
    run_timed(program, args, limit, 20)
}

fn run_timed(
    program: &str,
    args: &[std::ffi::OsString],
    limit: usize,
    seconds: u64,
) -> Result<Vec<u8>> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("Starting {program}"))?;
    let stdout = child.stdout.take().context("Missing process output")?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("{program} timed out");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let bytes = reader
        .join()
        .map_err(|_| anyhow::anyhow!("Media reader failed"))??;
    ensure!(
        status.success() && bytes.len() <= limit,
        "{program} failed or exceeded output limit"
    );
    Ok(bytes)
}

fn input_args(path: &Path) -> Result<Vec<std::ffi::OsString>> {
    Ok(vec![
        "-protocol_whitelist".into(),
        "file,pipe".into(),
        "-format_whitelist".into(),
        demuxer(path)?.into(),
        "-f".into(),
        demuxer(path)?.into(),
    ])
}

fn inspect(path: &Path) -> Result<(u64, u64, Option<u64>)> {
    let mut args = input_args(path)?;
    args.extend([
        "-v".into(),
        "error".into(),
        "-show_entries".into(),
        "stream=codec_type,width,height:format=duration".into(),
        "-of".into(),
        "json".into(),
        path.as_os_str().into(),
    ]);
    let bytes = run("ffprobe", &args, 64 * 1024)?;
    let info: serde_json::Value = serde_json::from_slice(&bytes)?;
    let stream = info["streams"]
        .as_array()
        .and_then(|s| s.iter().find(|s| s["codec_type"] == "video"))
        .context("No video stream")?;
    let width = stream["width"].as_u64().context("Missing width")?;
    let height = stream["height"].as_u64().context("Missing height")?;
    ensure!(
        (1..=8192).contains(&width) && (1..=8192).contains(&height),
        "Invalid image dimensions"
    );
    let duration = info["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|d| d.is_finite() && *d > 0. && *d <= 7. * 24. * 3600.)
        .map(|d| (d * 1000.).round() as u64);
    Ok((width, height, duration))
}

pub fn probe(root: &Path, video: &str, thumbnail: Option<&str>) -> Result<Media> {
    let video = path(root, video).context("Check the video path")?;
    ensure!(
        matches!(demuxer(&video)?, "mov" | "matroska"),
        "Expected video"
    );
    let video_hash = hash(&video)?;
    let (_, _, duration) = inspect(&video)?;
    let duration_ms = duration.context("Missing video duration")?;
    ensure!(duration_ms > 0, "Empty video");
    ensure!(
        video_hash == hash(&video)?,
        "Video changed during inspection"
    );
    let thumbnail_hash = thumbnail
        .map(|name| -> Result<String> {
            let thumb = path(root, name).context("Check the thumbnail path")?;
            ensure!(
                matches!(demuxer(&thumb)?, "png_pipe" | "jpeg_pipe"),
                "Expected PNG or JPEG"
            );
            ensure!(
                (4..=50 * 1024 * 1024).contains(&fs::metadata(&thumb)?.len()),
                "Choose a video thumbnail of at most 50 MiB"
            );
            let expected = hash(&thumb)?;
            let (width, _, _) = inspect(&thumb)?;
            ensure!(
                width >= 640,
                "Video thumbnails must be at least 640 pixels wide"
            );
            ensure!(
                hash(&thumb)? == expected,
                "Thumbnail changed during inspection"
            );
            Ok(expected)
        })
        .transpose()?;
    Ok(Media {
        duration_ms,
        video_hash,
        thumbnail_hash,
    })
}

pub fn frame(
    root: &Path,
    relative: &str,
    expected_hash: &str,
    at_ms: Option<u64>,
) -> Result<Vec<u8>> {
    let file = path(root, relative)?;
    ensure!(hash(&file)? == expected_hash, "Media changed");
    let kind = demuxer(&file)?;
    if let Some(time) = at_ms {
        ensure!(matches!(kind, "mov" | "matroska"), "Expected video");
        let (_, _, duration) = inspect(&file)?;
        ensure!(
            time < duration.context("Missing duration")?,
            "Frame outside video"
        );
    } else {
        ensure!(
            matches!(kind, "png_pipe" | "jpeg_pipe"),
            "Expected thumbnail"
        );
        inspect(&file)?;
    }
    let mut args: Vec<std::ffi::OsString> = vec!["-nostdin".into(), "-v".into(), "error".into()];
    args.extend(input_args(&file)?);
    if let Some(time) = at_ms {
        args.extend([
            "-ss".into(),
            format!("{}.{:03}", time / 1000, time % 1000).into(),
        ]);
    }
    args.extend([
        "-i".into(),
        file.as_os_str().into(),
        "-map".into(),
        "0:v:0".into(),
        "-frames:v".into(),
        "1".into(),
        "-vf".into(),
        "scale=480:270:force_original_aspect_ratio=decrease,pad=480:270:(ow-iw)/2:(oh-ih)/2".into(),
        "-pix_fmt".into(),
        "rgb24".into(),
        "-f".into(),
        "rawvideo".into(),
        "pipe:1".into(),
    ]);
    let bytes = run("ffmpeg", &args, 480 * 270 * 3)?;
    ensure!(bytes.len() == 480 * 270 * 3, "Incomplete preview");
    ensure!(
        hash(&file)? == expected_hash,
        "Media changed during preview"
    );
    Ok(bytes)
}

/// Render into a fresh private directory. Only the first picture and optional
/// first audio stream travel to the derivative, never chapters or tags.
pub(super) fn render_segment(input: &Path, output: &Path, start: u64, length: u64) -> Result<()> {
    let mut args: Vec<std::ffi::OsString> =
        vec!["-nostdin".into(), "-n".into(), "-v".into(), "error".into()];
    args.extend(input_args(input)?);
    args.extend([
        "-ss".into(),
        format!("{start}ms").into(),
        "-i".into(),
        input.as_os_str().into(),
        "-t".into(),
        format!("{length}ms").into(),
    ]);
    args.extend(["-map","0:v:0","-map","0:a:0?","-map_metadata","-1","-map_chapters","-1",
        "-vf","scale=w='min(iw,1920)':h='min(ih,1920)':force_original_aspect_ratio=decrease:force_divisible_by=2",
        "-c:v","libx264","-preset","veryfast","-threads","4","-pix_fmt","yuv420p","-c:a","aac",
        "-fs","67108864","-f","mp4"].into_iter().map(std::ffi::OsString::from));
    args.push(output.as_os_str().into());
    run("ffmpeg", &args, 1024)?;
    ensure!(
        fs::metadata(output)?.len() < 67108864,
        "Render too large. Choose a shorter range."
    );
    Ok(())
}

pub(super) fn play_segment(input: &Path) -> Result<()> {
    play(
        input,
        &["-window_title", "QT clip review", "-x", "720"],
        120,
    )
}

pub(in crate::workbench) fn play_reel(input: &Path) -> Result<()> {
    play(
        input,
        &["-window_title", "QT Reel", "-x", "360", "-y", "640"],
        140,
    )
}

fn play(input: &Path, window: &[&str], timeout: u64) -> Result<()> {
    let mut args = input_args(input)?;
    args.extend(
        ["-autoexit", "-loglevel", "error"]
            .into_iter()
            .chain(window.iter().copied())
            .chain(["-i"])
            .map(std::ffi::OsString::from),
    );
    args.push(input.as_os_str().into());
    run_timed("ffplay", &args, 1024, timeout)?;
    Ok(())
}

pub(in crate::workbench) fn reel_cover(
    path: &Path,
    at_ms: u64,
) -> Result<(u64, u32, u32, Vec<u8>)> {
    ensure!(
        path.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("mp4")),
        "Expected staged reel.mp4"
    );
    let mut probe = input_args(path)?;
    let entries = concat!(
        "stream=codec_type,codec_name,width,height,sample_aspect_ratio:",
        "stream_tags=rotate:stream_side_data=rotation:stream_disposition=attached_pic:",
        "format=duration:format_tags=major_brand"
    );
    probe.extend(
        ["-v", "error", "-show_entries", entries, "-of", "json"]
            .into_iter()
            .map(std::ffi::OsString::from),
    );
    probe.push(path.as_os_str().into());
    let value: serde_json::Value = serde_json::from_slice(&run("ffprobe", &probe, 64 * 1024)?)?;
    ensure!(
        value["format"]["tags"]["major_brand"]
            .as_str()
            .is_some_and(|name| name.trim() != "qt"),
        "Expected MP4 container"
    );
    let streams = value["streams"].as_array().context("Missing streams")?;
    let mut videos = streams.iter().filter(|s| s["codec_type"] == "video");
    let video = videos.next().context("Missing video")?;
    ensure!(
        videos.next().is_none() && streams.len() <= 2,
        "Use a single video with at most one audio stream"
    );
    ensure!(video["codec_name"] == "h264", "Reel must be H.264");
    let width = video["width"].as_u64().context("Invalid width")?;
    let height = video["height"].as_u64().context("Invalid height")?;
    ensure!(
        width > 0
            && height > 0
            && width <= 2160
            && height <= 3840
            && width.checked_mul(16) == height.checked_mul(9),
        "Reel must be unrotated 9:16 within bounds"
    );
    ensure!(
        video["sample_aspect_ratio"].as_str() == Some("1:1"),
        "Reel pixels must be square"
    );
    ensure!(
        video["tags"]["rotate"].as_str().is_none()
            && video["side_data_list"].as_array().is_none_or(|v| v
                .iter()
                .all(|d| d["rotation"].as_i64().is_none_or(|r| r == 0))),
        "Rotated reels are unsupported"
    );
    for stream in streams {
        ensure!(
            stream["codec_type"] == "video"
                || (stream["codec_type"] == "audio" && stream["codec_name"] == "aac"),
            "Unsupported reel stream"
        );
        ensure!(
            stream["disposition"]["attached_pic"] != 1,
            "Attached images are unsupported"
        );
    }
    let duration = value["format"]["duration"]
        .as_str()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0. && *v <= 120.)
        .context("Invalid reel duration")?;
    let duration_ms = (duration * 1000.).round() as u64;
    ensure!(at_ms < duration_ms, "Cover time outside reel");
    let mut args: Vec<std::ffi::OsString> = vec![
        "-nostdin".into(),
        "-v".into(),
        "error".into(),
        "-ss".into(),
        format!("{at_ms}ms").into(),
    ];
    args.extend(input_args(path)?);
    args.extend([
        "-i".into(),
        path.as_os_str().into(),
        "-map".into(),
        "0:v:0".into(),
        "-frames:v".into(),
        "1".into(),
        "-vf".into(),
        "scale='min(iw,1080)':'min(ih,1920)'".into(),
        "-threads".into(),
        "1".into(),
        "-map_metadata".into(),
        "-1".into(),
        "-f".into(),
        "image2pipe".into(),
        "-vcodec".into(),
        "mjpeg".into(),
        "pipe:1".into(),
    ]);
    let jpeg = run("ffmpeg", &args, 8 * 1024 * 1024)?;
    ensure!(
        jpeg.starts_with(&[0xff, 0xd8, 0xff]),
        "Incomplete reel cover"
    );
    Ok((duration_ms, width as u32, height as u32, jpeg))
}

pub(super) fn sample_segment(input: &Path) -> Result<Vec<u8>> {
    let mut args: Vec<std::ffi::OsString> = vec!["-nostdin".into(), "-v".into(), "error".into()];
    args.extend(input_args(input)?);
    args.extend(["-i".into(), input.as_os_str().into()]);
    args.extend(["-map","0:v:0","-vf","fps=4,scale=320:180:force_original_aspect_ratio=decrease,pad=320:180:(ow-iw)/2:(oh-ih)/2",
        "-pix_fmt","rgb24","-f","rawvideo","pipe:1"].into_iter().map(std::ffi::OsString::from));
    let bytes = run("ffmpeg", &args, 320 * 180 * 3 * 241)?;
    ensure!(
        !bytes.is_empty() && bytes.len() % (320 * 180 * 3) == 0,
        "Incomplete video preview"
    );
    Ok(bytes)
}

/// Encode a bounded, full-width candidate from a revision-checked video frame.
pub(super) fn thumbnail_png(
    root: &Path,
    relative: &str,
    expected: &str,
    time: u64,
) -> Result<Vec<u8>> {
    let file = path(root, relative)?;
    ensure!(hash(&file)? == expected, "Media changed");
    ensure!(
        matches!(demuxer(&file)?, "mov" | "matroska"),
        "Expected video"
    );
    let (_, _, duration) = inspect(&file)?;
    ensure!(
        time < duration.context("Missing duration")?,
        "Frame outside video"
    );
    let mut args: Vec<std::ffi::OsString> = vec!["-nostdin".into(), "-v".into(), "error".into()];
    args.extend(input_args(&file)?);
    args.extend([
        "-ss".into(),
        format!("{}.{:03}", time / 1000, time % 1000).into(),
        "-i".into(),
        file.as_os_str().into(),
        "-map".into(),
        "0:v:0".into(),
        "-frames:v".into(),
        "1".into(),
        "-vf".into(),
        "scale=w='min(iw,1920)':h='min(ih,1920)':force_original_aspect_ratio=decrease".into(),
        "-threads".into(),
        "1".into(),
        "-f".into(),
        "image2pipe".into(),
        "-vcodec".into(),
        "png".into(),
        "pipe:1".into(),
    ]);
    let bytes = run("ffmpeg", &args, 16 * 1024 * 1024)?;
    ensure!(
        bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "Incomplete thumbnail"
    );
    ensure!(
        bytes.len() >= 24
            && u32::from_be_bytes(bytes[16..20].try_into().unwrap_or_default()) >= 640,
        "Thumbnail must be at least 640 pixels wide"
    );
    ensure!(hash(&file)? == expected, "Media changed during preview");
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unsafe_paths() -> Result<()> {
        let root = tempfile::tempdir()?;
        fs::write(root.path().join("visible.txt"), "ok")?;
        fs::write(root.path().join(".hidden"), "secret")?;
        assert!(path(root.path(), "visible.txt").is_ok());
        for name in ["../visible.txt", ".hidden", "/etc/passwd", "a\\b", ""] {
            assert!(path(root.path(), name).is_err(), "{name}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.path().join("visible.txt"), root.path().join("link"))?;
            assert!(path(root.path(), "link").is_err());
        }
        Ok(())
    }

    #[test]
    fn optional_real_media_probe_and_preview() -> Result<()> {
        let Some(root) = std::env::var_os("QT_PUBLISHER_FIXTURE") else {
            return Ok(());
        };
        let root = std::path::PathBuf::from(root);
        let media = probe(&root, "title-cards.mp4", Some("thumbnail.png"))?;
        assert!(media.duration_ms > 0);
        assert_eq!(
            frame(&root, "title-cards.mp4", &media.video_hash, Some(0))?.len(),
            480 * 270 * 3
        );
        assert_eq!(
            frame(
                &root,
                "thumbnail.png",
                media.thumbnail_hash.as_deref().unwrap(),
                None
            )?
            .len(),
            480 * 270 * 3
        );
        assert!(
            frame(
                &root,
                "title-cards.mp4",
                &media.video_hash,
                Some(media.duration_ms)
            )
            .is_err()
        );
        assert!(frame(&root, "thumbnail.png", "wrong", None).is_err());
        Ok(())
    }
}
