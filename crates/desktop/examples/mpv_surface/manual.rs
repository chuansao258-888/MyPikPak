//! Visible-mode checklist page and manual.json writer (M8-R50). Pure string
//! and JSON logic: testable without a window; automation never launches the
//! visible mode itself (M8-R4). The smoke mode runs the same page off-screen.

use std::path::{Path, PathBuf};

use crate::ffi::{ProbeError, ProbeResult};

/// 人工检查表：每一项一句话说明"看什么"（用户阅读简体中文）。
pub const MANUAL_ITEMS: &[(&str, &str)] = &[
    (
        "item1-surface-render",
        "看画面本身：颜色是否正常，不应出现绿幕、偏色或画面错位。",
    ),
    (
        "item2-dpi-100",
        "系统在 100% 缩放下：对照页眉的比例和尺寸数字，看视频是否铺满窗口、边缘对齐、细节清晰。",
    ),
    (
        "item2-dpi-150",
        "系统在 150% 缩放下：重复上面的观察，页眉的比例应随之变化，画面不应模糊或偏移。",
    ),
    (
        "item3-fullscreen",
        "点「全屏」再按 Esc 退出：看进入/退出是否顺滑，退出后焦点应回到全屏按钮。",
    ),
    (
        "item6-controls-visible",
        "播放中看底部控制条：控件应清晰浮在视频之上，不被视频盖住。",
    ),
    (
        "item6-hit-test",
        "移动鼠标点按各按钮：点击位置与按钮一致，不应点不到或点错。",
    ),
    (
        "item6-fade-2p5s",
        "静止 2.5 秒后控件淡出：淡出期间视频画面应继续正常播放、无卡顿。",
    ),
    (
        "audio-switch",
        "本样片有两条音轨：切换后听声音是否变化、是否仍有声音。",
    ),
    (
        "subtitle-switch",
        "字幕切换为「简体中文」后：看字幕是否显示在画面上且时间正确。",
    ),
];

/// One checklist verdict row for manual.json.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManualRecord {
    pub item: String,
    pub verdict: String,
    pub note: String,
}

/// Intent parsed from a protocol request under `mpvprobe://probe/…`.
/// On Windows WebView2 the custom scheme maps to `http://mpvprobe.localhost`,
/// so both `img` requests (fire/record/ready) and same-origin `fetch`
/// (state polling) arrive here.
#[derive(Clone, Debug, PartialEq)]
pub enum ProbeCommand {
    /// The page finished loading and its protocol works (smoke gate).
    Ready,
    /// JSON status for the page header (polling also proves fetch works).
    State,
    Play,
    Pause,
    SeekRelative(f64),
    ToggleFullscreen,
    /// Quit = flush manual.json, release the player, exit with code 0.
    Quit,
    Record(ManualRecord),
    Invalid,
}

pub fn parse_probe_query(query: &str) -> ProbeCommand {
    let mut action = String::new();
    let mut arg = String::new();
    let mut item = String::new();
    let mut verdict = String::new();
    let mut note = String::new();
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        match k {
            "a" => action = v.to_string(),
            "d" => arg = v.to_string(),
            "item" => item = url_decode(v),
            "verdict" => verdict = v.to_string(),
            "note" => note = url_decode(v),
            _ => {}
        }
    }
    match action.as_str() {
        "ready" => ProbeCommand::Ready,
        "state" => ProbeCommand::State,
        "play" => ProbeCommand::Play,
        "pause" => ProbeCommand::Pause,
        "fs" => ProbeCommand::ToggleFullscreen,
        "quit" => ProbeCommand::Quit,
        "seekf" | "seekb" => {
            let dir = if action == "seekb" { -1.0 } else { 1.0 };
            let secs = arg.parse::<f64>().unwrap_or(5.0) * dir;
            ProbeCommand::SeekRelative(secs)
        }
        "record" if !item.is_empty() && (verdict == "pass" || verdict == "fail") => {
            ProbeCommand::Record(ManualRecord {
                item,
                verdict,
                note,
            })
        }
        _ => ProbeCommand::Invalid,
    }
}

fn url_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = &bytes[i + 1..i + 3];
                let val = std::str::from_utf8(hex)
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok());
                match val {
                    Some(v) => {
                        out.push(v);
                        i += 3;
                    }
                    None => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Merges a verdict into the manual.json document, keyed by item id.
/// Re-recording an item overwrites the previous verdict (the user can go
/// back and change their judgement before quitting).
pub fn merge_manual(existing: Option<serde_json::Value>, rec: &ManualRecord) -> serde_json::Value {
    let mut manual = match existing {
        Some(root) => root
            .get("manual")
            .and_then(|m| m.as_object().cloned())
            .unwrap_or_default(),
        None => serde_json::Map::new(),
    };
    manual.insert(
        rec.item.clone(),
        serde_json::json!({ "verdict": rec.verdict, "note": rec.note }),
    );
    serde_json::json!({ "schemaVersion": 1, "manual": manual })
}

/// manual.json is the user's live record, so updates merge; only raw probe
/// result files carry the never-overwrite rule (M8-R53).
pub fn write_manual(path: &Path, value: &serde_json::Value) -> ProbeResult<()> {
    let pretty = serde_json::to_string_pretty(value)
        .map_err(|e| ProbeError::Usage(format!("manual json: {e}")))?;
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(path, pretty).map_err(|e| ProbeError::Win32(format!("manual.json: {e}")))
}

/// The overlay page. Header shows the running file, the surface mode and a
/// live status line (scale factor, window size in physical pixels, surface
/// size, fullscreen, pause position) polled via same-origin fetch. Keys:
/// Esc toggles fullscreen (focus returns to the button), arrows ±5 s.
pub fn manual_page_html(file: &str, mode: &str) -> String {
    let rows = MANUAL_ITEMS
        .iter()
        .map(|(id, label)| {
            format!(
                "<li id=\"row-{id}\"><span>{label}</span><span class=\"v\"><button \
                 onclick=\"verdict('{id}','pass')\">通过</button><button \
                 onclick=\"verdict('{id}','fail')\">未通过</button></span></li>"
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        r#"<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><title>mpv 表面探针 · 人工检查</title>
<style>
 html,body{{margin:0;height:100%;background:transparent;color:#fff;font:14px system-ui}}
 #head{{position:fixed;left:12px;top:8px;background:rgba(16,18,22,.85);padding:6px 10px;border-radius:8px;max-width:560px}}
 #stat{{color:#9fd0ff}}
 #bar{{position:fixed;left:0;right:0;bottom:0;background:rgba(16,18,22,.92);padding:10px 16px;
       transition:opacity 400ms;display:flex;gap:8px;align-items:center}}
 #bar.faded{{opacity:0;pointer-events:none}}
 #check{{position:fixed;right:8px;top:8px;width:430px;max-height:78vh;overflow:auto;
         background:rgba(16,18,22,.92);padding:10px;border-radius:8px}}
 #check li{{margin:8px 0}}
 #check button.on{{outline:2px solid #8fd48f}}
 button{{cursor:pointer}}
</style></head><body>
<div id="head">正在播放：<b>{file}</b>　表面模式：<b>{mode}</b><br><span id="stat">状态：等待页面上报…</span></div>
<div id="bar">
 <button onclick="fire('play')">播放</button>
 <button onclick="fire('pause')">暂停</button>
 <button onclick="fire('seekf')">前进5秒</button>
 <button onclick="fire('seekb')">后退5秒</button>
 <button id="fsbtn" onclick="goFullscreen(this)">全屏（或按 Esc）</button>
 <button onclick="fire('quit')">保存并退出</button>
 <span id="hint">静止 2.5 秒后控件淡出，移动鼠标恢复；方向键=±5秒</span>
</div>
<div id="check"><b>人工检查表（可反复修改，退出前最后一次点击为准）</b><ul>
{rows}
</ul></div>
<script>
 let t, lastFs = null, wantFs = null, fsNow = false;
 function poke(){{document.getElementById('bar').classList.remove('faded');
   clearTimeout(t);t=setTimeout(()=>document.getElementById('bar').classList.add('faded'),2500);}}
 ['mousemove','pointerdown'].forEach(e=>addEventListener(e,poke));poke();
 function fire(a){{const q = a.startsWith('seek') ? a+'&d=5' : a;
   new Image().src='cmd?a='+q+'&_cb='+Date.now();}}
 function goFullscreen(btn){{lastFs = btn; wantFs = !fsNow; fire('fs');}}
 function verdict(item,v){{
   new Image().src='cmd?a=record&item='+encodeURIComponent(item)+'&verdict='+v+'&_cb='+Date.now();
   const row=document.getElementById('row-'+item);
   row.querySelectorAll('button').forEach(b=>b.classList.toggle('on',b.textContent===(v==='pass'?'通过':'未通过')));
   row.style.color=v==='pass'?'#8fd48f':'#e2888a';}}
 addEventListener('keydown',e=>{{
   if(e.key==='Escape'){{lastFs = document.getElementById('fsbtn'); wantFs = !fsNow; fire('fs'); e.preventDefault();}}
   else if(e.key==='ArrowRight') fire('seekf');
   else if(e.key==='ArrowLeft') fire('seekb');}});
 new Image().src='cmd?a=ready&_cb='+Date.now();
 async function poll(){{
   try{{
     const r = await fetch('cmd?a=state', {{cache:'no-store'}});
     if(!r.ok) return;
     const j = await r.json();
     fsNow = j.fullscreen;
     document.getElementById('stat').textContent =
       '状态：比例 '+j.scale.toFixed(2)+'，窗口 '+j.winW+'×'+j.winH+' px，表面 '+j.surfW+'×'+j.surfH+
       '，'+(j.fullscreen?'全屏中':'窗口中')+'，'+(j.paused?'已暂停':'播放中')+'，位置 '+j.timePos.toFixed(1)+'s';
     if(wantFs !== null && j.fullscreen !== wantFs){{ wantFs = null; if(lastFs) lastFs.focus(); }}
   }}catch(e){{}}
 }}
 setInterval(poll, 800); poll();
</script></body></html>"#
    )
}

/// Where the WebView profile lives: the probe dir is the samples' parent;
/// the webview data goes to `<probe>/webview` (M8-R50).
pub fn webview_dir(samples: &Path) -> Option<PathBuf> {
    samples.parent().map(|p| p.join("webview"))
}
