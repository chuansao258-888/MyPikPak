use super::*;
use crate::platform::{
    diag::capture_events,
    engine_process::EngineError,
    subtitle_ai::{
        fetch,
        store::{FileGrant, Store},
    },
};
use mypikpak_core::playback::subtitle_ai::ports::PartStore;
use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::Notify;

struct MapPaths(Mutex<HashMap<PartId, PathBuf>>);

impl MapPaths {
    fn new(entries: Vec<(PartId, PathBuf)>) -> Self {
        Self(Mutex::new(entries.into_iter().collect()))
    }
}

impl EnginePaths for MapPaths {
    fn ready_path(&self, part: PartId) -> Option<PathBuf> {
        self.0.lock().unwrap().get(&part).cloned()
    }
}

struct PendingRunner {
    started: Arc<Notify>,
    dropped: Arc<AtomicBool>,
}

impl RunsPrograms for PendingRunner {
    fn run<'a>(
        &'a self,
        _: &'a EngineSpec,
        _: Duration,
    ) -> PinFuture<'a, Result<Output, EngineError>> {
        let started = self.started.clone();
        let dropped = self.dropped.clone();
        Box::pin(async move {
            struct Guard(Arc<AtomicBool>);
            impl Drop for Guard {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::SeqCst);
                }
            }
            let _guard = Guard(dropped);
            started.notify_one();
            std::future::pending().await
        })
    }
}

type RunHandler = Box<dyn Fn(usize, &EngineSpec) -> Result<Output, EngineError> + Send + Sync>;

struct ScriptedRunner {
    calls: Mutex<Vec<EngineSpec>>,
    timeouts: Mutex<Vec<Duration>>,
    handler: RunHandler,
}

impl ScriptedRunner {
    fn new(
        handler: impl Fn(usize, &EngineSpec) -> Result<Output, EngineError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            timeouts: Mutex::new(Vec::new()),
            handler: Box::new(handler),
        }
    }

    fn calls(&self) -> Vec<EngineSpec> {
        self.calls.lock().unwrap().clone()
    }

    fn timeouts(&self) -> Vec<Duration> {
        self.timeouts.lock().unwrap().clone()
    }
}

impl RunsPrograms for ScriptedRunner {
    fn run<'a>(
        &'a self,
        spec: &'a EngineSpec,
        limit: Duration,
    ) -> PinFuture<'a, Result<Output, EngineError>> {
        let mut calls = self.calls.lock().unwrap();
        let index = calls.len();
        calls.push(spec.clone());
        drop(calls);
        self.timeouts.lock().unwrap().push(limit);
        let result = (self.handler)(index, spec);
        Box::pin(async move { result })
    }
}

fn make_engine_dir(base: &Path) -> PathBuf {
    let dir = base.join("engine");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(CLI_EXE), b"stub").unwrap();
    std::fs::write(dir.join(VAD_EXE), b"stub").unwrap();
    dir
}

fn make_sound_file(dir: &Path, start_ms: u64, length_ms: u64) -> SoundFile {
    let token = "0123456789abcdef".repeat(4);
    let path = dir.join(format!("sound-{token}.wav"));
    // Minimal 16 kHz mono 16-bit PCM WAV with 100 ms of silence (3,200 bytes).
    let data_len: u32 = 3_200;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(&cut::wav_header(data_len));
    wav.resize(44 + data_len as usize, 0);
    std::fs::write(&path, wav).unwrap();
    SoundFile {
        piece: Piece {
            start_ms,
            length_ms,
        },
        path,
    }
}

fn ok_output(stdout: &[u8], stderr: &[u8]) -> Output {
    Output {
        code: Some(0),
        stdout: stdout.to_vec(),
        stderr: stderr.to_vec(),
        cut: false,
    }
}

fn sample_ojf(text: &str) -> Vec<u8> {
    format!(
        r#"{{"result":{{"language":"ja"}},"transcription":[{{"offsets":{{"from":100,"to":800}},"text":"{text}","tokens":[{{"text":"{text}","offsets":{{"from":100,"to":800}},"p":0.95}}]}}]}}"#
    )
    .into_bytes()
}

fn arg_after(spec: &EngineSpec, flag: &str) -> Option<String> {
    spec.args
        .windows(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| pair[1].to_string_lossy().into_owned())
}

#[tokio::test]
async fn sai_r9_dropping_the_work_ends_the_program() {
    let dir = tempfile::tempdir().unwrap();
    let engine_dir = make_engine_dir(dir.path());
    let model = dir.path().join("whisper.bin");
    let vad = dir.path().join("silero.bin");
    std::fs::write(&model, b"m").unwrap();
    std::fs::write(&vad, b"v").unwrap();
    let sound = make_sound_file(dir.path(), 0, 5_000);

    let paths = Arc::new(MapPaths::new(vec![
        (PartId::WhisperCpu, engine_dir),
        (PartId::WhisperLargeV3, model),
        (PartId::SileroVad, vad),
    ]));
    let started = Arc::new(Notify::new());
    let dropped = Arc::new(AtomicBool::new(false));
    let runner = Arc::new(PendingRunner {
        started: started.clone(),
        dropped: dropped.clone(),
    });
    let engine = WhisperEngine::with_runner(paths, runner);

    let mut fut = engine.listen(&sound, None, &[]);
    tokio::select! {
        _ = &mut fut => panic!("pending runner should not finish"),
        _ = started.notified() => {}
    }
    drop(fut);
    assert!(dropped.load(Ordering::SeqCst));
}

#[tokio::test]
async fn sai_r8_files_of_listening_are_gone_after_an_error_too() {
    let dir = tempfile::tempdir().unwrap();
    let engine_dir = make_engine_dir(dir.path());
    let model = dir.path().join("whisper.bin");
    let vad = dir.path().join("silero.bin");
    std::fs::write(&model, b"m").unwrap();
    std::fs::write(&vad, b"v").unwrap();
    let sound = make_sound_file(dir.path(), 0, 100);
    let json_path = json_path_for(&output_stem_for(&sound.path));

    let paths = Arc::new(MapPaths::new(vec![
        (PartId::WhisperCpu, engine_dir.clone()),
        (PartId::WhisperLargeV3, model.clone()),
        (PartId::SileroVad, vad.clone()),
    ]));

    // First pass: whisper-cli writes JSON then fails with exit code 2.
    let runner = Arc::new(ScriptedRunner::new(|index, spec| {
        if index == 0 {
            return Ok(ok_output(b"Speech segment 0: start = 0, end = 10\n", b""));
        }
        if index == 1 {
            return Ok(ok_output(
                b"",
                b"whisper_full_with_state: auto-detected language: ja (p = 0.90)\n",
            ));
        }
        let stem = arg_after(spec, "-of").unwrap();
        std::fs::write(format!("{stem}.json"), sample_ojf("hi")).unwrap();
        Ok(Output {
            code: Some(2),
            stdout: Vec::new(),
            stderr: b"boom".to_vec(),
            cut: false,
        })
    }));
    let engine = WhisperEngine::with_runner(paths.clone(), runner);
    let err = engine.listen(&sound, None, &[]).await.unwrap_err();
    assert_eq!(err, DomainError::FileFailed);
    assert!(!json_path.exists());
    assert!(sound.path.exists());

    // Second pass: cut WAV and JSON are both removed on error.
    let runner2 = Arc::new(ScriptedRunner::new(|_, spec| {
        let stem = arg_after(spec, "-of").unwrap();
        std::fs::write(format!("{stem}.json"), b"broken json").unwrap();
        Ok(ok_output(b"", b""))
    }));
    let engine2 = WhisperEngine::with_runner(paths, runner2.clone());
    let err2 = engine2
        .listen(&sound, None, &[Piece::between(0, 50)])
        .await
        .unwrap_err();
    assert_eq!(err2, DomainError::FileFailed);
    let call = &runner2.calls()[0];
    let cut_wav = arg_after(call, "-f").unwrap();
    let cut_stem = arg_after(call, "-of").unwrap();
    assert!(!Path::new(&cut_wav).exists());
    assert!(!Path::new(&format!("{cut_stem}.json")).exists());
    assert!(sound.path.exists());
}

#[test]
fn sai_r8_the_log_of_listening_holds_numbers_only() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let engine_dir = make_engine_dir(dir.path());
    let model = dir.path().join("whisper.bin");
    let vad = dir.path().join("silero.bin");
    std::fs::write(&model, b"m").unwrap();
    std::fs::write(&vad, b"v").unwrap();
    let sound = make_sound_file(dir.path(), 0, 5_000);
    let marker = "SECRET_FILM_DIALOGUE_MARKER_991";

    let paths = Arc::new(MapPaths::new(vec![
        (PartId::WhisperCuda, engine_dir),
        (PartId::WhisperLargeV3, model),
        (PartId::SileroVad, vad),
    ]));
    let runner = Arc::new(ScriptedRunner::new(move |index, spec| {
        if index == 0 || index == 2 {
            return Ok(ok_output(
                b"Speech segment 0: start = 10, end = 80\n",
                marker.as_bytes(),
            ));
        }
        if index == 1 {
            return Ok(ok_output(
                marker.as_bytes(),
                format!(
                    "whisper_full_with_state: auto-detected language: ja (p = 0.90)\n{marker}\n"
                )
                .as_bytes(),
            ));
        }
        let stem = arg_after(spec, "-of").unwrap();
        std::fs::write(format!("{stem}.json"), sample_ojf(marker)).unwrap();
        Ok(ok_output(marker.as_bytes(), marker.as_bytes()))
    }));
    let engine = WhisperEngine::with_runner(paths.clone(), runner);

    let (result, events) = capture_events(|| {
        runtime.block_on(async {
            let found = engine.find_language(&sound).await?;
            let heard = engine.listen(&sound, None, &[]).await?;
            Ok::<_, DomainError>((found, heard))
        })
    });
    let (found, heard) = result.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(heard.lines.len(), 1);
    assert_eq!(events.len(), 2);
    let (_, lang_target, lang_line) = &events[0];
    assert_eq!(lang_target, "subtitle_ai");
    assert!(lang_line.contains("op=whisper_language"), "{lang_line}");
    assert!(lang_line.contains("code=ok"), "{lang_line}");
    assert!(lang_line.contains("count=1"), "{lang_line}");
    assert!(!lang_line.contains(marker), "{lang_line}");
    let (_, target, line) = &events[1];
    assert_eq!(target, "subtitle_ai");
    assert!(line.contains("op=whisper_listen"), "{line}");
    assert!(line.contains("code=ok"), "{line}");
    assert!(line.contains("elapsed_ms="), "{line}");
    assert!(line.contains("count=1"), "{line}");
    assert!(line.contains("exit_code=0"), "{line}");
    assert!(!line.contains(marker), "{line}");

    // CUDA driver failure logs one fixed error word with no second try.
    let cuda_runner = Arc::new(ScriptedRunner::new(move |_, _| {
        Ok(Output {
            code: Some(1),
            stdout: Vec::new(),
            stderr: format!("CUDA driver version is insufficient {marker}").into_bytes(),
            cut: false,
        })
    }));
    let cuda_engine = WhisperEngine::with_runner(paths, cuda_runner.clone());
    let (cuda_result, cuda_events) =
        capture_events(|| runtime.block_on(cuda_engine.listen(&sound, None, &[])));
    assert_eq!(cuda_result.unwrap_err(), DomainError::FileFailed);
    assert_eq!(cuda_runner.calls().len(), 1);
    assert_eq!(cuda_events.len(), 1);
    let cuda_line = &cuda_events[0].2;
    assert!(cuda_line.contains("code=cuda_driver"), "{cuda_line}");
    assert!(cuda_line.contains("exit_code=1"), "{cuda_line}");
    assert!(!cuda_line.contains(marker), "{cuda_line}");
}

#[tokio::test]
async fn sai_r3_a_found_or_picked_model_is_used_where_it_is() {
    struct NoHttp;
    impl fetch::PartHttp for NoHttp {
        fn get<'a>(
            &'a self,
            _: &'a str,
            _: u64,
        ) -> PinFuture<'a, Result<fetch::PartResponse, DomainError>> {
            Box::pin(async { Err(DomainError::NetworkFailed) })
        }
    }

    let app_dir = tempfile::tempdir().unwrap();
    let external_dir = tempfile::tempdir().unwrap();
    let picked_model = external_dir.path().join("my-custom-whisper.bin");
    // Valid ggml Whisper header: magic + vocab + audio_context=1500.
    let mut header = 0x6767_6d6cu32.to_le_bytes().to_vec();
    header.extend_from_slice(&51_866u32.to_le_bytes());
    header.extend_from_slice(&1_500u32.to_le_bytes());
    std::fs::write(&picked_model, &header).unwrap();

    let store = Arc::new(Store::new(
        app_dir.path().to_path_buf(),
        Arc::new(FileGrant(picked_model.clone())),
        Arc::new(NoHttp),
    ));
    store
        .use_picked(PartId::WhisperLargeV3, "picked-grant")
        .await
        .unwrap();
    assert_eq!(
        store.ready_path(PartId::WhisperLargeV3),
        Some(picked_model.clone())
    );
    assert_eq!(
        store.ready_path(PartId::WhisperLargeV3Turbo),
        Some(picked_model.clone())
    );

    // Combine real Store model path with stub engine/VAD paths.
    struct StoreWithEngine {
        store: Arc<Store>,
        engine_dir: PathBuf,
        vad: PathBuf,
    }
    impl EnginePaths for StoreWithEngine {
        fn ready_path(&self, part: PartId) -> Option<PathBuf> {
            match part {
                PartId::WhisperCpu => Some(self.engine_dir.clone()),
                PartId::SileroVad => Some(self.vad.clone()),
                other => self.store.ready_path(other),
            }
        }
    }

    let engine_dir = make_engine_dir(app_dir.path());
    let vad = external_dir.path().join("silero.bin");
    std::fs::write(&vad, b"v").unwrap();
    let sound = make_sound_file(app_dir.path(), 0, 5_000);
    let paths = Arc::new(StoreWithEngine {
        store,
        engine_dir,
        vad,
    });
    let runner = Arc::new(ScriptedRunner::new(|index, spec| {
        if index == 0 || index == 2 {
            return Ok(ok_output(b"Speech segment 0: start = 0, end = 50\n", b""));
        }
        if index == 1 {
            return Ok(ok_output(
                b"",
                b"whisper_full_with_state: auto-detected language: ja (p = 0.90)\n",
            ));
        }
        let stem = arg_after(spec, "-of").unwrap();
        std::fs::write(format!("{stem}.json"), sample_ojf("ok")).unwrap();
        Ok(ok_output(b"", b""))
    }));
    let engine = WhisperEngine::with_runner(paths, runner.clone());
    engine.find_language(&sound).await.unwrap();
    engine.listen(&sound, None, &[]).await.unwrap();

    let calls = runner.calls();
    assert_eq!(calls.len(), 4);
    assert!(calls[0].program.ends_with(VAD_EXE));
    assert!(calls[1].program.ends_with(CLI_EXE));
    assert!(calls[2].program.ends_with(VAD_EXE));
    assert!(calls[3].program.ends_with(CLI_EXE));
    assert_eq!(
        arg_after(&calls[1], "-m").as_deref(),
        Some(picked_model.to_string_lossy().as_ref())
    );
    assert_eq!(
        arg_after(&calls[3], "-m").as_deref(),
        Some(picked_model.to_string_lossy().as_ref())
    );
    assert!(picked_model.exists());
}

fn args_after(spec: &EngineSpec, flag: &str) -> Vec<String> {
    spec.args
        .windows(2)
        .filter(|pair| pair[0] == flag)
        .map(|pair| pair[1].to_string_lossy().into_owned())
        .collect()
}

fn make_long_sound_file(dir: &Path, start_ms: u64, length_ms: u64) -> SoundFile {
    let token = "a".repeat(120);
    let path = dir.join(format!("sound-{token}.wav"));
    let data_len: u32 = 3_200;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(&cut::wav_header(data_len));
    wav.resize(44 + data_len as usize, 0);
    std::fs::write(&path, wav).unwrap();
    SoundFile {
        piece: Piece {
            start_ms,
            length_ms,
        },
        path,
    }
}

fn remaining_part_files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let is_part = path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains(".part-"));
        if is_part {
            found.push(path);
        }
    }
    found
}

#[tokio::test]
async fn sai_r10_many_pieces_are_heard_in_several_runs() {
    let dir = tempfile::tempdir().unwrap();
    let engine_dir = make_engine_dir(dir.path());
    let model = dir.path().join("whisper.bin");
    let vad = dir.path().join("silero.bin");
    std::fs::write(&model, b"m").unwrap();
    std::fs::write(&vad, b"v").unwrap();
    let sound = make_long_sound_file(dir.path(), 0, 100);
    let pieces: Vec<Piece> = (0..100u64)
        .map(|i| Piece {
            start_ms: i % 80,
            length_ms: 1 + (i % 5),
        })
        .collect();

    let paths = Arc::new(MapPaths::new(vec![
        (PartId::WhisperCpu, engine_dir),
        (PartId::WhisperLargeV3, model),
        (PartId::SileroVad, vad),
    ]));
    let runner = Arc::new(ScriptedRunner::new(|_, spec| {
        for stem in args_after(spec, "-of") {
            let idx = stem.rsplit("-").next().unwrap();
            std::fs::write(format!("{stem}.json"), sample_ojf(&format!("line-{idx}"))).unwrap();
        }
        Ok(ok_output(b"", b""))
    }));
    let engine = WhisperEngine::with_runner(paths, runner.clone());

    let heard = engine.listen(&sound, None, &pieces).await.unwrap();
    let calls = runner.calls();
    let timeouts = runner.timeouts();
    assert!(
        calls.len() > 1,
        "expected multiple batches, got {}",
        calls.len()
    );

    let mut seen_pieces = 0usize;
    let mut offset = 0usize;
    for (call, timeout) in calls.iter().zip(timeouts.iter()) {
        let cmd_len = args::command_line_utf16_len(call.program.as_os_str(), &call.args);
        assert!(
            cmd_len < SAI_WHISPER_MAX_CMD_UTF16,
            "command line length {cmd_len} exceeded limit"
        );
        let wavs = args_after(call, "-f");
        let batch_ms: u64 = pieces[offset..offset + wavs.len()]
            .iter()
            .map(|piece| piece.length_ms)
            .fold(0u64, u64::saturating_add);
        assert_eq!(*timeout, listen_timeout(batch_ms));
        offset += wavs.len();
        seen_pieces += wavs.len();
    }
    assert_eq!(seen_pieces, pieces.len());
    let texts: Vec<&str> = heard.lines.iter().map(|line| line.text.as_str()).collect();
    let expected: Vec<String> = (0..pieces.len()).map(|i| format!("line-{i}")).collect();
    assert_eq!(
        texts,
        expected.iter().map(String::as_str).collect::<Vec<_>>()
    );
    assert!(remaining_part_files(dir.path()).is_empty());
    assert!(sound.path.exists());
}

#[tokio::test]
async fn sai_r10_one_failed_batch_keeps_no_files() {
    let dir = tempfile::tempdir().unwrap();
    let engine_dir = make_engine_dir(dir.path());
    let model = dir.path().join("whisper.bin");
    let vad = dir.path().join("silero.bin");
    std::fs::write(&model, b"m").unwrap();
    std::fs::write(&vad, b"v").unwrap();
    let sound = make_long_sound_file(dir.path(), 0, 100);
    let pieces: Vec<Piece> = (0..100u64)
        .map(|i| Piece {
            start_ms: i % 90,
            length_ms: 1,
        })
        .collect();

    let paths = Arc::new(MapPaths::new(vec![
        (PartId::WhisperCpu, engine_dir),
        (PartId::WhisperLargeV3, model),
        (PartId::SileroVad, vad),
    ]));
    let runner = Arc::new(ScriptedRunner::new(|index, spec| {
        for stem in args_after(spec, "-of") {
            std::fs::write(format!("{stem}.json"), sample_ojf("ok")).unwrap();
        }
        if index == 1 {
            return Ok(Output {
                code: Some(2),
                stdout: Vec::new(),
                stderr: b"boom".to_vec(),
                cut: false,
            });
        }
        Ok(ok_output(b"", b""))
    }));
    let engine = WhisperEngine::with_runner(paths, runner.clone());

    let err = engine.listen(&sound, None, &pieces).await.unwrap_err();
    assert_eq!(err, DomainError::FileFailed);
    assert_eq!(runner.calls().len(), 2);
    assert!(remaining_part_files(dir.path()).is_empty());
    assert!(sound.path.exists());
}

#[tokio::test]
async fn sai_r5_the_language_is_found_at_several_places() {
    let dir = tempfile::tempdir().unwrap();
    let engine_dir = make_engine_dir(dir.path());
    let model = dir.path().join("whisper.bin");
    let vad = dir.path().join("silero.bin");
    std::fs::write(&model, b"m").unwrap();
    std::fs::write(&vad, b"v").unwrap();
    let sound = make_sound_file(dir.path(), 0, 600_000);

    let paths = Arc::new(MapPaths::new(vec![
        (PartId::WhisperCpu, engine_dir.clone()),
        (PartId::WhisperLargeV3, model.clone()),
        (PartId::SileroVad, vad.clone()),
    ]));
    let runner = Arc::new(ScriptedRunner::new(|index, _spec| {
        if index == 0 {
            let mut out = String::new();
            for i in 0..40u64 {
                let start = i * 1_500;
                let end = start + 800;
                out.push_str(&format!(
                    "Speech segment {i}: start = {start}, end = {end}\n"
                ));
            }
            return Ok(ok_output(out.as_bytes(), b""));
        }
        let stderr = "\
whisper_full_with_state: auto-detected language: en (p = 0.90)
whisper_full_with_state: auto-detected language: ja (p = 0.60)
whisper_full_with_state: auto-detected language: ja (p = 0.60)
whisper_full_with_state: auto-detected language: ja (p = 0.60)
";
        Ok(ok_output(b"", stderr.as_bytes()))
    }));
    let engine = WhisperEngine::with_runner(paths.clone(), runner.clone());

    let found = engine.find_language(&sound).await.unwrap();
    let calls = runner.calls();
    assert_eq!(calls.len(), 2);

    let lang_call = &calls[1];
    assert!(lang_call.program.ends_with(CLI_EXE));
    assert!(lang_call.args.iter().any(|arg| arg == "-dl"));
    assert_eq!(arg_after(lang_call, "-l").as_deref(), Some("auto"));
    assert!(!lang_call.args.iter().any(|arg| arg == "-np"));
    assert!(args_after(lang_call, "-f").len() >= 4);

    // Raw per-place entries, not summed.
    assert_eq!(found.len(), 4);
    assert_eq!(found[0].0.as_str(), "en");
    assert!((found[0].1 - 0.9).abs() < 1e-4);
    assert!(
        found[1..]
            .iter()
            .all(|(code, p)| code.as_str() == "ja" && (*p - 0.6).abs() < 1e-4)
    );
    assert!(remaining_part_files(dir.path()).is_empty());
    assert!(sound.path.exists());

    // Cut files are also removed after an engine error.
    let failing = Arc::new(ScriptedRunner::new(|index, _spec| {
        if index == 0 {
            let out = "Speech segment 0: start = 0, end = 1000\n";
            return Ok(ok_output(out.as_bytes(), b""));
        }
        Ok(Output {
            code: Some(1),
            stdout: Vec::new(),
            stderr: b"boom".to_vec(),
            cut: false,
        })
    }));
    let engine = WhisperEngine::with_runner(paths, failing);
    assert_eq!(
        engine.find_language(&sound).await.unwrap_err(),
        DomainError::FileFailed
    );
    assert!(remaining_part_files(dir.path()).is_empty());
    assert!(sound.path.exists());
}
