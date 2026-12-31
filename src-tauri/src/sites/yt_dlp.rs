use crate::error::{AppError, AppResult};
use crate::runtime::AppRuntime;
use regex::Regex;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
#[cfg(target_os = "android")]
use tauri::path::BaseDirectory;
use tauri::Manager;
use tauri_plugin_shell::process::{CommandChild, CommandEvent};
use tauri_plugin_shell::ShellExt;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command as TokioCommand;

pub struct SidecarRunner {
    runtime: AppRuntime,
}

impl SidecarRunner {
    pub fn new(runtime: AppRuntime) -> Self {
        Self { runtime }
    }

    fn resolve_binary_path(&self, name: &str) -> Option<PathBuf> {
        // On mobile, yt-dlp/gallery-dl from the binary installer are x86_64 Linux
        // and cannot run on ARM64 Android. Skip them and rely on sidecars or Rust extractors.
        #[cfg(mobile)]
        if name == "yt-dlp" || name == "gallery-dl" {
            return None;
        }

        // On Android, shell().sidecar() handles Resource-bundled binaries
        // via externalBin; don't resolve them by absolute path here.
        #[cfg(target_os = "android")]
        if name == "ffmpeg" || name == "ffprobe" {
            return None;
        }

        self.runtime.resolve_bin(name)
    }

    fn spawn_from_path(
        &self,
        path: &Path,
        args: &[String],
    ) -> AppResult<(tauri::async_runtime::Receiver<CommandEvent>, CommandChild)> {
        let app = self.runtime.require_app_handle()?;
        let (rx, child) = app
            .shell()
            .command(path.to_string_lossy().as_ref())
            .args(args)
            .spawn()
            .map_err(|e| AppError::Download(format!("spawn {}: {e}", path.display())))?;
        Ok((rx, child))
    }

    /// Headless / Docker: spawn via tokio and stream stdout/stderr lines.
    async fn run_std_cancellable(
        &self,
        name: &str,
        args: &[String],
        cancel: Arc<AtomicBool>,
        on_line: impl FnMut(&str),
        output_dir: Option<&str>,
    ) -> AppResult<String> {
        let mut on_line = on_line;
        let bin = self
            .resolve_binary_path(name)
            .unwrap_or_else(|| PathBuf::from(name));
        let mut child = TokioCommand::new(&bin)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| AppError::Download(format!("spawn {}: {e}", bin.display())))?;

        let (line_tx, mut line_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        if let Some(out) = child.stdout.take() {
            let tx = line_tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(out).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        if let Some(err) = child.stderr.take() {
            let tx = line_tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(err).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        drop(line_tx);

        let mut destination = String::new();
        loop {
            if !cancel.load(Ordering::Relaxed) {
                let _ = child.kill().await;
                return Err(AppError::Download("stopped".into()));
            }
            tokio::select! {
                biased;
                _ = tokio::time::sleep(std::time::Duration::from_millis(200)) => {
                    if let Ok(Some(status)) = child.try_wait() {
                        if !status.success() {
                            return Err(AppError::Download(format!(
                                "{name} exited with code {:?}",
                                status.code()
                            )));
                        }
                        break;
                    }
                }
                line = line_rx.recv() => {
                    match line {
                        Some(line) => {
                            on_line(&line);
                            if let Some(path) = Self::parse_destination(&line) {
                                destination = path;
                            }
                        }
                        None => {
                            let status = child.wait().await.map_err(|e| {
                                AppError::Download(format!("{name} wait: {e}"))
                            })?;
                            if !cancel.load(Ordering::Relaxed) {
                                return Err(AppError::Download("stopped".into()));
                            }
                            if !status.success() {
                                return Err(AppError::Download(format!(
                                    "{name} exited with code {:?}",
                                    status.code()
                                )));
                            }
                            break;
                        }
                    }
                }
            }
        }

        if destination.trim().is_empty() {
            if let Some(dir) = output_dir {
                if let Some(found) = resolve_newest_media(Path::new(dir)) {
                    return Ok(found);
                }
            }
            return Err(AppError::Download(format!(
                "{name} finished but no output destination was reported"
            )));
        }
        Ok(destination)
    }

    async fn run_std_capture(&self, name: &str, args: &[String]) -> AppResult<String> {
        let bin = self
            .resolve_binary_path(name)
            .unwrap_or_else(|| PathBuf::from(name));
        let output = TokioCommand::new(&bin)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .await
            .map_err(|e| AppError::Download(format!("spawn {}: {e}", bin.display())))?;
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        if !output.status.success() {
            let detail = if stderr.trim().is_empty() {
                stdout.trim().to_string()
            } else {
                stderr.trim().to_string()
            };
            return Err(AppError::Download(format!(
                "{name} exited with code {:?}{}",
                output.status.code(),
                if detail.is_empty() {
                    String::new()
                } else {
                    format!(": {detail}")
                }
            )));
        }
        Ok(stdout)
    }

    async fn run_std_lines(
        &self,
        name: &str,
        args: &[String],
        mut on_line: impl FnMut(&str),
    ) -> AppResult<String> {
        let bin = self
            .resolve_binary_path(name)
            .unwrap_or_else(|| PathBuf::from(name));
        let mut child = TokioCommand::new(&bin)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| AppError::Download(format!("spawn {}: {e}", bin.display())))?;

        let (line_tx, mut line_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        if let Some(out) = child.stdout.take() {
            let tx = line_tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(out).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        if let Some(err) = child.stderr.take() {
            let tx = line_tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(err).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        drop(line_tx);

        let mut destination = String::new();
        while let Some(line) = line_rx.recv().await {
            on_line(&line);
            if let Some(path) = Self::parse_destination(&line) {
                destination = path;
            }
        }
        let status = child
            .wait()
            .await
            .map_err(|e| AppError::Download(format!("{name} wait: {e}")))?;
        if !status.success() {
            return Err(AppError::Download(format!(
                "{name} exited with code {:?}",
                status.code()
            )));
        }
        Ok(destination)
    }

    async fn run_std_gallery_dl(
        &self,
        name: &str,
        args: &[String],
        on_line: impl Fn(&str),
    ) -> AppResult<Vec<String>> {
        let bin = self
            .resolve_binary_path(name)
            .unwrap_or_else(|| PathBuf::from(name));
        let mut child = TokioCommand::new(&bin)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| AppError::Download(format!("spawn {}: {e}", bin.display())))?;

        let (line_tx, mut line_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        if let Some(out) = child.stdout.take() {
            let tx = line_tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(out).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        if let Some(err) = child.stderr.take() {
            let tx = line_tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(err).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        drop(line_tx);

        let mut destinations = Vec::new();
        while let Some(line) = line_rx.recv().await {
            on_line(&line);
            if let Some(path) = crate::downloads::gallery_dl::parse_gallery_dl_path(&line) {
                destinations.push(path);
            }
            if let Some(path) = Self::parse_destination(&line) {
                destinations.push(path);
            }
        }
        let status = child
            .wait()
            .await
            .map_err(|e| AppError::Download(format!("{name} wait: {e}")))?;
        if !status.success() {
            return Err(AppError::Download(format!(
                "{name} exited with code {:?}",
                status.code()
            )));
        }
        Ok(destinations)
    }

    pub async fn run_yt_dlp(
        &self,
        url: &str,
        output_dir: &str,
        template: &str,
        cookies_file: Option<&Path>,
        cancel: Arc<AtomicBool>,
        on_line: impl Fn(&str),
        format_args: &[String],
    ) -> AppResult<String> {
        let output = format!("{output_dir}/{template}");
        let mut args = vec![
            url.to_string(),
            "-o".to_string(),
            output,
            "--newline".to_string(),
            "--progress".to_string(),
            "--no-overwrites".to_string(),
            // Emit final path explicitly (newer yt-dlp); Destination: is not always printed.
            "--print".to_string(),
            "after_move:filepath".to_string(),
            "--print".to_string(),
            "filepath".to_string(),
        ];
        args.extend(format_args.iter().cloned());
        if let Some(cookies) = cookies_file {
            args.push("--cookies".to_string());
            args.push(cookies.to_string_lossy().to_string());
        }
        self.spawn_cancellable("yt-dlp", &args, cancel, on_line, Some(output_dir))
            .await
    }

    /// Soft subtitle fetch beside an existing video (`--skip-download`).
    /// Writes `{stem}.{lang}.vtt` using the video stem so listing does not
    /// depend on the original naming template.
    pub async fn fetch_subtitles(
        &self,
        url: &str,
        video_path: &Path,
        cookies_file: Option<&Path>,
        cancel: Arc<AtomicBool>,
    ) -> AppResult<()> {
        let dir = video_path
            .parent()
            .ok_or_else(|| AppError::Download("video has no parent directory".into()))?;
        let stem = video_path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::Download("video has no file stem".into()))?;
        let output = dir.join(format!("{stem}.%(ext)s"));
        let mut args = vec![
            url.to_string(),
            "-o".to_string(),
            output.to_string_lossy().to_string(),
            "--skip-download".to_string(),
            "--write-subs".to_string(),
            "--write-auto-subs".to_string(),
            "--sub-langs".to_string(),
            "all,-live_chat".to_string(),
            "--convert-subs".to_string(),
            "vtt".to_string(),
            "--no-overwrites".to_string(),
            "--no-playlist".to_string(),
            "--newline".to_string(),
        ];
        if let Some(cookies) = cookies_file {
            args.push("--cookies".to_string());
            args.push(cookies.to_string_lossy().to_string());
        }
        self.spawn_cancellable(
            "yt-dlp",
            &args,
            cancel,
            |_| {},
            Some(&dir.to_string_lossy()),
        )
        .await?;
        Ok(())
    }

    /// Build yt-dlp `-f` / `-S` args from download quality prefs.
    pub fn format_selection_args(
        quality: crate::models::DownloadQuality,
        prefer_mp4: bool,
    ) -> Vec<String> {
        use crate::models::DownloadQuality;
        let height = match quality {
            DownloadQuality::Best => None,
            DownloadQuality::Height1080 => Some(1080u32),
            DownloadQuality::Height720 => Some(720),
            DownloadQuality::Height480 => Some(480),
        };

        let mut args = Vec::new();
        if prefer_mp4 {
            let format = match height {
                Some(h) => format!(
                    "bv*[height<={h}][ext=mp4]+ba[ext=m4a]/b[height<={h}][ext=mp4]/bv*[height<={h}]+ba/b[height<={h}]/b"
                ),
                None => {
                    "bv*[ext=mp4]+ba[ext=m4a]/b[ext=mp4]/bv*+ba/b".to_string()
                }
            };
            args.push("-f".to_string());
            args.push(format);
            args.push("-S".to_string());
            args.push("res,ext:mp4:m4a".to_string());
        } else if let Some(h) = height {
            args.push("-f".to_string());
            args.push(format!("bv*[height<={h}]+ba/b[height<={h}]/b"));
        }
        args
    }

    /// Resolve metadata for a single URL via yt-dlp `-J` (no download).
    pub async fn resolve_media_json(
        &self,
        url: &str,
        cookies_file: Option<&Path>,
    ) -> AppResult<serde_json::Value> {
        self.resolve_media_json_inner(url, cookies_file, false)
            .await
    }

    /// Like [`Self::resolve_media_json`] plus `--write-comments`, so the dump
    /// carries the top-level `comments` array read-only comment views use (R49).
    pub async fn resolve_media_json_with_comments(
        &self,
        url: &str,
        cookies_file: Option<&Path>,
    ) -> AppResult<serde_json::Value> {
        self.resolve_media_json_inner(url, cookies_file, true).await
    }

    async fn resolve_media_json_inner(
        &self,
        url: &str,
        cookies_file: Option<&Path>,
        with_comments: bool,
    ) -> AppResult<serde_json::Value> {
        let mut args = vec![
            url.to_string(),
            "-J".to_string(),
            "--no-warnings".to_string(),
            "--no-playlist".to_string(),
            "--user-agent".to_string(),
            crate::sites::BROWSER_UA.to_string(),
            "--add-header".to_string(),
            format!("Referer:{url}"),
        ];
        if with_comments {
            args.push("--write-comments".to_string());
        }
        if let Some(cookies) = cookies_file {
            args.push("--cookies".to_string());
            args.push(cookies.to_string_lossy().to_string());
        }
        let raw = self.run_capture("yt-dlp", &args).await?;
        serde_json::from_str(&raw)
            .map_err(|e| AppError::Download(format!("yt-dlp JSON parse: {e}")))
    }

    pub async fn run_gallery_dl(
        &self,
        url: &str,
        output_dir: &str,
        on_line: impl Fn(&str),
    ) -> AppResult<Vec<String>> {
        let args = vec![
            url.to_string(),
            "-d".to_string(),
            output_dir.to_string(),
            "--no-mtime".to_string(),
        ];
        self.spawn_gallery_dl("gallery-dl", &args, on_line).await
    }

    async fn spawn_gallery_dl(
        &self,
        name: &str,
        args: &[String],
        on_line: impl Fn(&str),
    ) -> AppResult<Vec<String>> {
        if self.runtime.is_headless() {
            return self.run_std_gallery_dl(name, args, on_line).await;
        }
        let app = self.runtime.require_app_handle()?;
        let sidecar_result = app
            .shell()
            .sidecar(format!("binaries/{name}"))
            .map(|cmd| cmd.args(args).spawn());

        match sidecar_result {
            Ok(Ok((rx, _child))) => self.consume_gallery_dl(rx, name, on_line).await,
            _ => {
                let (rx, _child) = app
                    .shell()
                    .command(name)
                    .args(args)
                    .spawn()
                    .map_err(|e| AppError::Download(format!("spawn {name}: {e}")))?;
                self.consume_gallery_dl(rx, name, on_line).await
            }
        }
    }

    pub async fn list_flat_playlist(
        &self,
        url: &str,
        page: u32,
        page_size: u32,
        cookies_file: Option<&Path>,
    ) -> AppResult<Vec<(String, String, String, Option<String>)>> {
        let start = (page.saturating_sub(1)) * page_size + 1;
        let end = page * page_size;
        let mut args = vec![
            url.to_string(),
            "--flat-playlist".to_string(),
            "-J".to_string(),
            "--no-warnings".to_string(),
            format!("--playlist-start={start}"),
            format!("--playlist-end={end}"),
        ];
        if let Some(cookies) = cookies_file {
            args.push("--cookies".to_string());
            args.push(cookies.to_string_lossy().to_string());
        }
        let raw = self.run_capture("yt-dlp", &args).await?;
        parse_flat_playlist_json(&raw)
    }

    /// Expand channel/search/playlist URLs up to `max_entries` videos.
    pub async fn list_flat_playlist_all(
        &self,
        url: &str,
        max_entries: u32,
        cookies_file: Option<&Path>,
    ) -> AppResult<Vec<(String, String, String, Option<String>)>> {
        let mut args = vec![
            url.to_string(),
            "--flat-playlist".to_string(),
            "-J".to_string(),
            "--no-warnings".to_string(),
            format!("--playlist-end={max_entries}"),
        ];
        if let Some(cookies) = cookies_file {
            args.push("--cookies".to_string());
            args.push(cookies.to_string_lossy().to_string());
        }
        let raw = self.run_capture("yt-dlp", &args).await?;
        parse_flat_playlist_json(&raw)
    }

    async fn spawn_cancellable(
        &self,
        name: &str,
        args: &[String],
        cancel: Arc<AtomicBool>,
        mut on_line: impl FnMut(&str),
        output_dir: Option<&str>,
    ) -> AppResult<String> {
        // On Android, use the youtubedl-android Kotlin plugin for yt-dlp downloads.
        #[cfg(target_os = "android")]
        if name == "yt-dlp" {
            let app = self.runtime.require_app_handle()?;
            let output = crate::mobile::ytdlp_bridge::execute(app, args)?;
            // Feed all output lines to the callback (progress won't stream in real-time).
            for line in output.stdout.lines() {
                on_line(line);
            }
            for line in output.stderr.lines() {
                on_line(line);
            }
            if let Some(err) = android_bridge_error(&output) {
                return Err(err);
            }
            // Parse the combined output for destination path.
            let mut destination = String::new();
            for line in output.stdout.lines() {
                if let Some(path) = Self::parse_destination(line) {
                    destination = path;
                }
            }
            return Ok(destination);
        }

        if self.runtime.is_headless() {
            return self
                .run_std_cancellable(name, args, cancel, on_line, output_dir)
                .await;
        }

        if let Some(path) = self.resolve_binary_path(name) {
            let (rx, child) = self.spawn_from_path(&path, args)?;
            return self
                .consume_cancellable(rx, child, name, cancel, on_line, output_dir)
                .await;
        }

        let app = self.runtime.require_app_handle()?;
        let (rx, child) = app
            .shell()
            .command(name)
            .args(args)
            .spawn()
            .map_err(|e| AppError::Download(format!("spawn {name}: {e}")))?;
        self.consume_cancellable(rx, child, name, cancel, on_line, output_dir)
            .await
    }

    async fn consume_cancellable(
        &self,
        mut rx: tauri::async_runtime::Receiver<CommandEvent>,
        child: CommandChild,
        name: &str,
        cancel: Arc<AtomicBool>,
        mut on_line: impl FnMut(&str),
        output_dir: Option<&str>,
    ) -> AppResult<String> {
        let mut destination = String::new();
        let mut line_buf = String::new();
        loop {
            if !cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                return Err(AppError::Download("stopped".into()));
            }
            let event = tokio::select! {
                biased;
                _ = tokio::time::sleep(std::time::Duration::from_millis(200)) => {
                    continue;
                }
                event = rx.recv() => event,
            };
            let Some(event) = event else {
                break;
            };
            match event {
                CommandEvent::Stdout(chunk) | CommandEvent::Stderr(chunk) => {
                    let text = String::from_utf8_lossy(&chunk);
                    feed_lines(&mut line_buf, &text, |line| {
                        on_line(line);
                        if let Some(path) = Self::parse_destination(line) {
                            destination = path;
                        }
                    });
                }
                CommandEvent::Terminated(payload) => {
                    if !cancel.load(Ordering::Relaxed) {
                        return Err(AppError::Download("stopped".into()));
                    }
                    if payload.code != Some(0) {
                        return Err(AppError::Download(format!(
                            "{name} exited with code {:?}",
                            payload.code
                        )));
                    }
                    break;
                }
                _ => {}
            }
        }
        feed_lines_flush(&mut line_buf, |line| {
            on_line(line);
            if let Some(path) = Self::parse_destination(line) {
                destination = path;
            }
        });

        if destination.trim().is_empty() {
            if let Some(dir) = output_dir {
                if let Some(found) = resolve_newest_media(Path::new(dir)) {
                    return Ok(found);
                }
            }
            return Err(AppError::Download(format!(
                "{name} finished but no output destination was reported"
            )));
        }
        Ok(destination)
    }

    pub async fn run_capture_for_stream_url(
        &self,
        name: &str,
        args: &[String],
    ) -> AppResult<String> {
        self.run_capture(name, args).await.map_err(|e| {
            #[cfg(mobile)]
            {
                AppError::Other(format!(
                    "Failed to resolve stream: {e}. \
                     This site isn't supported for on-device streaming. \
                     Connect Remote LAN to a desktop host, or download first."
                ))
            }
            #[cfg(not(mobile))]
            {
                AppError::Other(format!(
                    "Failed to resolve stream: {e}. Install {name} in Settings → Library for playback support."
                ))
            }
        })
    }

    async fn run_capture(&self, name: &str, args: &[String]) -> AppResult<String> {
        // On Android, use the youtubedl-android Kotlin plugin for yt-dlp commands.
        #[cfg(target_os = "android")]
        if name == "yt-dlp" {
            let app = self.runtime.require_app_handle()?;
            let output = crate::mobile::ytdlp_bridge::execute(app, args)?;
            if let Some(err) = android_bridge_error(&output) {
                return Err(err);
            }
            return Ok(output.stdout);
        }

        if self.runtime.is_headless() {
            return self.run_std_capture(name, args).await;
        }

        let app = self.runtime.require_app_handle()?;
        let mut rx = if let Some(path) = self.resolve_binary_path(name) {
            let (rx, _child) = self.spawn_from_path(&path, args)?;
            rx
        } else {
            let sidecar_result = app
                .shell()
                .sidecar(format!("binaries/{name}"))
                .map(|cmd| cmd.args(args).spawn());

            match sidecar_result {
                Ok(Ok((rx, _child))) => rx,
                _ => {
                    let (rx, _child) = app
                        .shell()
                        .command(name)
                        .args(args)
                        .spawn()
                        .map_err(|e| AppError::Download(format!("spawn {name}: {e}")))?;
                    rx
                }
            }
        };

        let mut stdout = String::new();
        let mut stderr = String::new();
        let mut code = None;
        while let Some(event) = rx.recv().await {
            match event {
                CommandEvent::Stdout(line) => {
                    stdout.push_str(&String::from_utf8_lossy(&line));
                }
                CommandEvent::Stderr(line) => {
                    stderr.push_str(&String::from_utf8_lossy(&line));
                }
                CommandEvent::Terminated(payload) => {
                    code = payload.code;
                }
                _ => {}
            }
        }
        if code != Some(0) {
            let detail = if stderr.trim().is_empty() {
                stdout.trim().to_string()
            } else {
                stderr.trim().to_string()
            };
            return Err(AppError::Download(format!(
                "{name} exited with code {:?}{}",
                code,
                if detail.is_empty() {
                    String::new()
                } else {
                    format!(": {detail}")
                }
            )));
        }
        Ok(stdout)
    }

    /// On Android, extract a resource-bundled binary (ffmpeg/ffprobe) to the app
    /// data dir and set executable permissions.
    ///
    /// Deprecated: Android now uses youtubedl-android `FFmpeg.init` (see
    /// `ytdlp_bridge::ensure_media_tools`). Kept for diagnostics only.
    #[cfg(target_os = "android")]
    #[allow(dead_code)]
    pub fn extract_android_binary(&self, name: &str) -> Option<PathBuf> {
        let app = self.runtime.app_handle()?;
        let resource_path = app
            .path()
            .resolve(format!("binaries/{name}"), BaseDirectory::Resource)
            .ok()?;
        if !resource_path.exists() {
            return None;
        }

        let data_dir = self.runtime.data_dir().ok()?;
        let bin_dir = data_dir.join("bin");
        let _ = std::fs::create_dir_all(&bin_dir);
        let dest = bin_dir.join(name);

        // Only re-copy if the resource is newer or the destination doesn't exist.
        let need_copy = dest
            .metadata()
            .map(|m| {
                let src_mtime = resource_path
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok());
                let dst_mtime = m.modified().ok();
                src_mtime > dst_mtime
            })
            .unwrap_or(true);

        if need_copy {
            if std::fs::copy(&resource_path, &dest).is_err() {
                return None;
            }
        }

        // Set executable permissions (0o755).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = std::fs::Permissions::from_mode(0o755);
            if std::fs::set_permissions(&dest, perms).is_err() {
                return None;
            }
        }

        Some(dest)
    }

    pub async fn spawn_ffmpeg(
        &self,
        args: &[String],
        on_line: impl FnMut(&str),
    ) -> AppResult<String> {
        self.spawn("ffmpeg", args, on_line).await
    }

    /// Spawn ffmpeg while honoring `cancel` (kill child on stop). Used by
    /// HLS download / live record so Cancel actually stops the encode.
    ///
    /// Android `execute_media` has no mid-run kill — cancel is checked before
    /// start and after completion only (best-effort; does not block desktop).
    pub async fn spawn_ffmpeg_cancellable(
        &self,
        args: &[String],
        cancel: Arc<AtomicBool>,
        on_line: impl FnMut(&str),
    ) -> AppResult<String> {
        #[cfg(target_os = "android")]
        {
            let mut on_line = on_line;
            if !cancel.load(Ordering::Relaxed) {
                return Err(AppError::Download("stopped".into()));
            }
            let app = self.runtime.require_app_handle()?.clone();
            let args = args.to_vec();
            let text = tokio::task::spawn_blocking(move || {
                let _ = crate::mobile::ytdlp_bridge::ensure_media_tools(&app);
                crate::mobile::ytdlp_bridge::execute_media(&app, "ffmpeg", &args)
            })
            .await
            .map_err(|e| AppError::Download(format!("ffmpeg task failed: {e}")))??;
            for line in text.lines() {
                on_line(line);
            }
            if !cancel.load(Ordering::Relaxed) {
                return Err(AppError::Download("stopped".into()));
            }
            return Ok(text);
        }

        #[cfg(not(target_os = "android"))]
        {
            if self.runtime.is_headless() {
                return self
                    .run_std_cancellable("ffmpeg", args, cancel, on_line, None)
                    .await;
            }

            if let Some(path) = self.resolve_binary_path("ffmpeg") {
                let (rx, child) = self.spawn_from_path(&path, args)?;
                return self
                    .consume_cancellable(rx, child, "ffmpeg", cancel, on_line, None)
                    .await;
            }

            let app = self.runtime.require_app_handle()?;
            let sidecar_result = app
                .shell()
                .sidecar("binaries/ffmpeg")
                .map(|cmd| cmd.args(args).spawn());

            match sidecar_result {
                Ok(Ok((rx, child))) => {
                    self.consume_cancellable(rx, child, "ffmpeg", cancel, on_line, None)
                        .await
                }
                _ => {
                    let (rx, child) = app
                        .shell()
                        .command("ffmpeg")
                        .args(args)
                        .spawn()
                        .map_err(|e| AppError::Download(format!("spawn ffmpeg: {e}")))?;
                    self.consume_cancellable(rx, child, "ffmpeg", cancel, on_line, None)
                        .await
                }
            }
        }
    }

    pub async fn spawn_ffprobe(&self, args: &[String]) -> AppResult<String> {
        self.spawn("ffprobe", args, |_| {}).await
    }

    /// Try running `<name> --version`. Returns the version string on success,
    /// or the stderr detail on failure. Used by `probe_sidecar` to give
    /// actionable diagnostics (e.g., "missing libavdevice.so.61 — needs static build").
    #[cfg(not(target_os = "android"))]
    pub async fn probe_version(&self, name: &str) -> Result<String, String> {
        match self.run_capture(name, &["--version".to_string()]).await {
            Ok(out) => {
                let first = out.lines().next().unwrap_or("").trim().to_string();
                Ok(first)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    /// Report the first line of `<name> --version` (sidecar first, then PATH).
    /// Returns `None` when the tool is not installed.
    #[cfg(not(target_os = "android"))]
    pub async fn tool_version(&self, name: &str) -> Option<String> {
        let out = self
            .run_capture(name, &["--version".to_string()])
            .await
            .ok()?;
        let first = out.lines().next()?.trim();
        if first.is_empty() {
            return None;
        }
        Some(first.chars().take(64).collect())
    }

    async fn spawn(
        &self,
        name: &str,
        args: &[String],
        on_line: impl FnMut(&str),
    ) -> AppResult<String> {
        // On Android, use youtubedl-android's native ffmpeg/ffprobe (via Kotlin plugin).
        // Linux BtbN sidecars in APK assets cannot execute on bionic and Resource
        // paths are asset:// URIs that std::fs cannot open.
        #[cfg(target_os = "android")]
        if name == "ffmpeg" || name == "ffprobe" {
            let app = self.runtime.require_app_handle()?.clone();
            let tool = name.to_string();
            let args = args.to_vec();
            let text = tokio::task::spawn_blocking(move || {
                // Ensure binaries are unpacked, then run.
                let _ = crate::mobile::ytdlp_bridge::ensure_media_tools(&app);
                crate::mobile::ytdlp_bridge::execute_media(&app, &tool, &args)
            })
            .await
            .map_err(|e| AppError::Download(format!("{name} task failed: {e}")))??;
            // Replay output for progress callbacks (best-effort; full text at end).
            let mut on_line = on_line;
            for line in text.lines() {
                on_line(line);
            }
            return Ok(text);
        }

        if self.runtime.is_headless() {
            return self.run_std_lines(name, args, on_line).await;
        }

        if let Some(path) = self.resolve_binary_path(name) {
            let (rx, _child) = self.spawn_from_path(&path, args)?;
            return self.consume(rx, name, on_line).await;
        }

        let app = self.runtime.require_app_handle()?;
        let sidecar_result = app
            .shell()
            .sidecar(format!("binaries/{name}"))
            .map(|cmd| cmd.args(args).spawn());

        match sidecar_result {
            Ok(Ok((rx, _child))) => self.consume(rx, name, on_line).await,
            _ => {
                let (rx, _child) = app
                    .shell()
                    .command(name)
                    .args(args)
                    .spawn()
                    .map_err(|e| AppError::Download(format!("spawn {name}: {e}")))?;
                self.consume(rx, name, on_line).await
            }
        }
    }

    async fn consume(
        &self,
        mut rx: tauri::async_runtime::Receiver<CommandEvent>,
        name: &str,
        mut on_line: impl FnMut(&str),
    ) -> AppResult<String> {
        let mut destination = String::new();
        while let Some(event) = rx.recv().await {
            match event {
                CommandEvent::Stdout(line) | CommandEvent::Stderr(line) => {
                    let text = String::from_utf8_lossy(&line);
                    on_line(&text);
                    if let Some(path) = Self::parse_destination(&text) {
                        destination = path;
                    }
                }
                CommandEvent::Terminated(payload) if payload.code != Some(0) => {
                    return Err(AppError::Download(format!(
                        "{name} exited with code {:?}",
                        payload.code
                    )));
                }
                _ => {}
            }
        }
        Ok(destination)
    }

    async fn consume_gallery_dl(
        &self,
        mut rx: tauri::async_runtime::Receiver<CommandEvent>,
        name: &str,
        on_line: impl Fn(&str),
    ) -> AppResult<Vec<String>> {
        let mut destinations = Vec::new();
        while let Some(event) = rx.recv().await {
            match event {
                CommandEvent::Stdout(line) | CommandEvent::Stderr(line) => {
                    let text = String::from_utf8_lossy(&line);
                    on_line(&text);
                    if let Some(path) = crate::downloads::gallery_dl::parse_gallery_dl_path(&text) {
                        destinations.push(path);
                    }
                    if let Some(path) = Self::parse_destination(&text) {
                        destinations.push(path);
                    }
                }
                CommandEvent::Terminated(payload) if payload.code != Some(0) => {
                    return Err(AppError::Download(format!(
                        "{name} exited with code {:?}",
                        payload.code
                    )));
                }
                _ => {}
            }
        }
        Ok(destinations)
    }

    pub fn parse_progress(line: &str) -> Option<f32> {
        let re = Regex::new(r"\[download\]\s+(\d+\.?\d*)%").ok()?;
        re.captures(line)
            .and_then(|c| c.get(1))
            .and_then(|m| m.as_str().parse().ok())
    }

    pub fn parse_destination(line: &str) -> Option<String> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return None;
        }

        let markers = ["[download] Destination: ", "Destination: "];
        for marker in markers {
            if let Some(idx) = trimmed.find(marker) {
                let path = trimmed[idx + marker.len()..].trim();
                if !path.is_empty() {
                    return Some(path.to_string());
                }
            }
        }

        // [Merger] Merging formats into "path"  or  into path
        if let Some(idx) = trimmed.find("[Merger] Merging formats into ") {
            let rest = trimmed[idx + "[Merger] Merging formats into ".len()..].trim();
            let path = rest.trim_matches('"').trim();
            if !path.is_empty() {
                return Some(path.to_string());
            }
        }

        // [download] path has already been downloaded
        if let Some(idx) = trimmed.find(" has already been downloaded") {
            let prefix = &trimmed[..idx];
            let path = prefix.strip_prefix("[download] ").unwrap_or(prefix).trim();
            if !path.is_empty() {
                return Some(path.to_string());
            }
        }

        // Bare filepath from --print (no leading [tag])
        if !trimmed.starts_with('[') && looks_like_media_path(trimmed) {
            return Some(trimmed.to_string());
        }

        None
    }
}

const MEDIA_EXTS: &[&str] = &[
    ".mp4", ".m4v", ".webm", ".mkv", ".avi", ".mov", ".wmv", ".flv", ".opus", ".m4a", ".mp3",
];

fn looks_like_media_path(s: &str) -> bool {
    let lower = s.to_lowercase();
    MEDIA_EXTS.iter().any(|ext| lower.ends_with(ext))
}

/// Append actionable guidance to site-block errors (403/Forbidden). Embedded
/// clients are fingerprinted and blocked far more often than desktop
/// browsers; cookies or Remote LAN mode usually fix it.
fn with_block_hint(detail: &str) -> String {
    if detail.contains("403") || detail.contains("Forbidden") || detail.contains("forbidden") {
        format!(
            "{detail} Site is blocking the embedded engine. Import cookies in Settings → Cookies, \
             update the yt-dlp engine in Settings → Library, or use Remote LAN mode."
        )
    } else {
        detail.to_string()
    }
}

/// Map a youtubedl-android plugin result to an actionable download error.
/// Returns `None` when the plugin reported success. Android-only in practice;
/// kept compiled on all targets so unit tests cover the mapping.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn android_bridge_error(output: &crate::mobile::ytdlp_bridge::YtDlpOutput) -> Option<AppError> {
    if output.exit_code == 0 {
        return None;
    }
    let detail = if output.stderr.trim().is_empty() {
        output.stdout.trim().to_string()
    } else {
        output.stderr.trim().to_string()
    };
    let suffix = if detail.is_empty() {
        String::new()
    } else {
        format!(": {}", with_block_hint(&detail))
    };
    Some(AppError::Download(format!(
        "yt-dlp exited with code {}{suffix}",
        output.exit_code
    )))
}

fn feed_lines(buf: &mut String, chunk: &str, mut on_line: impl FnMut(&str)) {
    buf.push_str(chunk);
    while let Some(idx) = buf.find('\n') {
        let line = buf[..idx].trim_end_matches('\r').to_string();
        buf.drain(..=idx);
        if !line.is_empty() {
            on_line(&line);
        }
    }
}

fn feed_lines_flush(buf: &mut String, mut on_line: impl FnMut(&str)) {
    let rest = buf.trim().to_string();
    buf.clear();
    if !rest.is_empty() {
        on_line(&rest);
    }
}

fn resolve_newest_media(root: &Path) -> Option<String> {
    if !root.exists() {
        return None;
    }
    let mut best: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
    for entry in walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
    {
        let path = entry.path();
        if !looks_like_media_path(&path.to_string_lossy()) {
            continue;
        }
        let modified = entry.metadata().ok()?.modified().ok()?;
        match &best {
            None => best = Some((modified, path.to_path_buf())),
            Some((prev, _)) if modified > *prev => best = Some((modified, path.to_path_buf())),
            _ => {}
        }
    }
    best.map(|(_, p)| p.to_string_lossy().to_string())
}

fn parse_flat_playlist_json(raw: &str) -> AppResult<Vec<(String, String, String, Option<String>)>> {
    let value: serde_json::Value = serde_json::from_str(raw.trim())
        .map_err(|e| AppError::Download(format!("yt-dlp JSON: {e}")))?;

    let entries = value
        .get("entries")
        .and_then(|e| e.as_array())
        .cloned()
        .unwrap_or_else(|| vec![value.clone()]);

    let mut out = Vec::new();
    for entry in entries {
        let Some(obj) = entry.as_object() else {
            continue;
        };
        let title = obj
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Untitled")
            .to_string();
        let url = obj
            .get("url")
            .or_else(|| obj.get("webpage_url"))
            .or_else(|| obj.get("original_url"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let Some(url) = url else { continue };
        let id = obj
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or(&url)
            .to_string();
        let thumbnail = thumbnail_from_entry(obj);
        out.push((id, title, url, thumbnail));
    }

    if out.is_empty() {
        return Err(AppError::Site(
            "No videos found for this profile or URL.".to_string(),
        ));
    }

    Ok(out)
}

fn thumbnail_from_entry(obj: &serde_json::Map<String, serde_json::Value>) -> Option<String> {
    if let Some(thumb) = obj.get("thumbnail").and_then(|v| v.as_str()) {
        if !thumb.is_empty() {
            return Some(thumb.to_string());
        }
    }
    obj.get("thumbnails")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.last())
        .and_then(|v| v.get("url"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

pub fn enrich_metadata_from_ytdlp_json(
    json: &serde_json::Value,
) -> (
    Vec<String>,
    Vec<String>,
    Option<String>,
    Option<u32>,
    Option<String>,
) {
    let performers = extract_string_array(json, &["performers", "artist", "artists"])
        .or_else(|| extract_single_string(json, "uploader").map(|s| vec![s]))
        .unwrap_or_default();

    let mut tags = extract_string_array(json, &["tags"]).unwrap_or_default();
    if let Some(categories) = extract_string_array(json, &["categories", "category"]) {
        for c in categories {
            if !tags.iter().any(|t| t.eq_ignore_ascii_case(&c)) {
                tags.push(c);
            }
        }
    }
    // Cap so a noisy dump-json doesn't flood the library.
    const MAX_TAGS: usize = 20;
    if tags.len() > MAX_TAGS {
        tags.truncate(MAX_TAGS);
    }

    let channel = extract_single_string(json, "uploader")
        .or_else(|| extract_single_string(json, "channel"))
        .or_else(|| extract_single_string(json, "uploader_id"));

    let duration = json
        .get("duration")
        .and_then(|v| v.as_u64())
        .map(|d| d as u32);

    let thumbnail_url = extract_single_string(json, "thumbnail").or_else(|| {
        json.get("thumbnails")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.last())
            .and_then(|v| v.get("url"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    });

    (performers, tags, channel, duration, thumbnail_url)
}

fn extract_single_string(json: &serde_json::Value, key: &str) -> Option<String> {
    json.get(key)
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

fn extract_string_array(json: &serde_json::Value, keys: &[&str]) -> Option<Vec<String>> {
    for key in keys {
        if let Some(arr) = json.get(*key).and_then(|v| v.as_array()) {
            let items: Vec<String> = arr
                .iter()
                .filter_map(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .collect();
            if !items.is_empty() {
                return Some(items);
            }
        }
        if let Some(s) = json
            .get(*key)
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            return Some(vec![s.to_string()]);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_destination_marker() {
        let p = SidecarRunner::parse_destination("[download] Destination: C:\\lib\\foo\\bar.mp4")
            .unwrap();
        assert!(p.ends_with("bar.mp4"));
    }

    #[test]
    fn parses_merger_line() {
        let p = SidecarRunner::parse_destination(
            "[Merger] Merging formats into \"/tmp/out/video.mp4\"",
        )
        .unwrap();
        assert_eq!(p, "/tmp/out/video.mp4");
    }

    #[test]
    fn parses_already_downloaded() {
        let p = SidecarRunner::parse_destination(
            "[download] D:\\lib\\clip.webm has already been downloaded",
        )
        .unwrap();
        assert_eq!(p, "D:\\lib\\clip.webm");
    }

    #[test]
    fn parses_bare_print_filepath() {
        let p = SidecarRunner::parse_destination("/home/user/vid.mkv").unwrap();
        assert_eq!(p, "/home/user/vid.mkv");
    }

    #[test]
    fn format_selection_prefers_mp4_with_height_cap() {
        use crate::models::DownloadQuality;
        let args = SidecarRunner::format_selection_args(DownloadQuality::Height720, true);
        assert!(args
            .windows(2)
            .any(|w| w[0] == "-f" && w[1].contains("height<=720")));
        assert!(args
            .windows(2)
            .any(|w| w[0] == "-S" && w[1].contains("ext:mp4")));
    }

    #[test]
    fn format_selection_best_without_mp4_is_empty() {
        use crate::models::DownloadQuality;
        let args = SidecarRunner::format_selection_args(DownloadQuality::Best, false);
        assert!(args.is_empty());
    }

    #[test]
    fn ignores_progress_lines() {
        assert!(SidecarRunner::parse_destination("[download]  45.2% of 10.00MiB").is_none());
    }

    #[test]
    fn feed_lines_handles_split_chunks() {
        let mut buf = String::new();
        let mut lines = Vec::new();
        feed_lines(&mut buf, "[download] Destina", |l| {
            lines.push(l.to_string())
        });
        feed_lines(&mut buf, "tion: /a/b.mp4\n", |l| lines.push(l.to_string()));
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("Destination:"));
    }

    #[test]
    fn block_hint_appends_guidance_on_403() {
        let msg = with_block_hint(
            "ERROR: [PornHub] 6a971478b2f82: Unable to download webpage: HTTP Error 403: Forbidden",
        );
        assert!(msg.contains("HTTP Error 403"));
        assert!(msg.contains("Settings → Cookies"));
        assert!(msg.contains("Remote LAN"));
    }

    #[test]
    fn block_hint_leaves_other_errors_alone() {
        let detail = "ERROR: Video unavailable";
        assert_eq!(with_block_hint(detail), detail);
    }

    #[test]
    fn android_bridge_error_none_on_success() {
        use crate::mobile::ytdlp_bridge::YtDlpOutput;
        let out = YtDlpOutput {
            stdout: "[download] Destination: /a/b.mp4".to_string(),
            stderr: String::new(),
            exit_code: 0,
        };
        assert!(android_bridge_error(&out).is_none());
    }

    #[test]
    fn android_bridge_error_prefers_stderr_and_hints() {
        use crate::mobile::ytdlp_bridge::YtDlpOutput;
        let out = YtDlpOutput {
            stdout: "WARNING: older than 90 days".to_string(),
            stderr: "ERROR: HTTP Error 403: Forbidden".to_string(),
            exit_code: -1,
        };
        let err = android_bridge_error(&out).expect("expected an error");
        let msg = err.to_string();
        assert!(msg.contains("code -1"));
        assert!(msg.contains("HTTP Error 403"));
        assert!(msg.contains("Settings → Cookies"));
        assert!(!msg.contains("older than 90 days"));
    }
}
