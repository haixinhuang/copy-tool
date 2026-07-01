use enigo::{Direction, Enigo, Keyboard, Settings};
use once_cell::sync::OnceCell;
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager};
use thiserror::Error;

#[cfg(not(target_os = "macos"))]
use enigo::Key;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TypingRequest {
    text: String,
    start_delay_seconds: u64,
    char_delay_ms: u64,
    line_delay_ms: u64,
}

#[derive(Debug, Serialize, Clone)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum TypingStatus {
    Countdown {
        job_id: u64,
        remaining_seconds: u64,
    },
    Started {
        job_id: u64,
        total: usize,
    },
    Progress {
        job_id: u64,
        done: usize,
        total: usize,
    },
    Stopped {
        job_id: u64,
        message: String,
    },
    Error {
        job_id: u64,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TypingAction {
    Text(char),
    Enter,
    Tab,
}

#[derive(Debug, Clone)]
struct TypingPlan {
    actions: Vec<TypingAction>,
    total_chars: usize,
}

#[derive(Debug, Error)]
enum TypingError {
    #[error("文本为空，请先粘贴内容或导入 .txt 文件。")]
    EmptyText,
    #[error("已有输入任务正在运行。")]
    AlreadyRunning,
    #[error("包含不支持输入的字符：{0}")]
    UnsupportedCharacter(char),
    #[error("键盘模拟初始化失败：{0}")]
    EmitterInit(String),
    #[error("键盘输入失败：{0}")]
    Emit(String),
}

struct TypingJob {
    job_id: u64,
    stop: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
}

struct AppState {
    current: Mutex<Option<TypingJob>>,
    next_job_id: AtomicU64,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            current: Mutex::new(None),
            next_job_id: AtomicU64::new(1),
        }
    }
}

impl AppState {
    fn clear_if_current(&self, running: &Arc<AtomicBool>) {
        if let Ok(mut current) = self.current.lock() {
            if current
                .as_ref()
                .is_some_and(|job| Arc::ptr_eq(&job.running, running))
            {
                *current = None;
            }
        }
    }
}

static GLOBAL_STOP: OnceCell<Arc<AtomicBool>> = OnceCell::new();

pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .setup(|app| {
            start_escape_listener();
            let _ = app.handle().emit(
                "typing://status",
                TypingStatus::Stopped {
                    job_id: 0,
                    message: "就绪".to_string(),
                },
            );
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            start_typing,
            stop_typing,
            permission_hint
        ])
        .run(tauri::generate_context!())
        .expect("failed to run copy-tool");
}

#[tauri::command]
fn permission_hint() -> String {
    #[cfg(target_os = "macos")]
    {
        "macOS：请优先运行 /Applications/copy-tool.app 并给它授予“辅助功能”权限。中文字符不会自动转拼音；如文本包含中文，执行前会提示确认。".to_string()
    }
    #[cfg(target_os = "windows")]
    {
        "Windows：请在普通桌面窗口中使用；UAC 安全桌面、锁屏、密码框或禁止模拟输入的控件不保证可用。".to_string()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        "当前平台仅用于开发验证；目标平台为 macOS 和 Windows。".to_string()
    }
}

#[tauri::command]
fn start_typing(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    request: TypingRequest,
) -> Result<u64, String> {
    let plan = TypingPlan::from_text(&request.text).map_err(|error| error.to_string())?;
    let stop = Arc::new(AtomicBool::new(false));
    let running = Arc::new(AtomicBool::new(true));
    let job_id = state.next_job_id.fetch_add(1, Ordering::SeqCst);

    {
        let mut current = state.current.lock().map_err(|_| "任务状态锁定失败。")?;
        if current
            .as_ref()
            .is_some_and(|job| job.running.load(Ordering::SeqCst))
        {
            return Err(TypingError::AlreadyRunning.to_string());
        }

        *current = Some(TypingJob {
            job_id,
            stop: stop.clone(),
            running: running.clone(),
        });
    }

    let global = GLOBAL_STOP.get_or_init(|| Arc::new(AtomicBool::new(false)));
    global.store(false, Ordering::SeqCst);

    thread::spawn(move || {
        let result = run_typing_job(
            app.clone(),
            job_id,
            plan,
            request,
            stop.clone(),
            global.clone(),
        );
        running.store(false, Ordering::SeqCst);
        app.state::<AppState>().clear_if_current(&running);

        if let Err(error) = result {
            if stop.load(Ordering::SeqCst) {
                return;
            }

            let _ = app.emit(
                "typing://status",
                TypingStatus::Error {
                    job_id,
                    message: error.to_string(),
                },
            );
        }
    });

    Ok(job_id)
}

#[tauri::command]
fn stop_typing(app: AppHandle, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let mut current = state.current.lock().map_err(|_| "任务状态锁定失败。")?;
    let active_job = current
        .take()
        .filter(|job| job.running.load(Ordering::SeqCst));

    if let Some(job) = active_job.as_ref() {
        job.stop.store(true, Ordering::SeqCst);
        job.running.store(false, Ordering::SeqCst);
    }
    if let Some(global) = GLOBAL_STOP.get() {
        global.store(true, Ordering::SeqCst);
    }

    if active_job.is_some() {
        let job_id = active_job.as_ref().map_or(0, |job| job.job_id);
        let _ = app.emit(
            "typing://status",
            TypingStatus::Stopped {
                job_id,
                message: "已强制停止，可以继续编辑后再次开始。".to_string(),
            },
        );
    } else {
        let _ = app.emit(
            "typing://status",
            TypingStatus::Stopped {
                job_id: 0,
                message: "当前没有正在运行的输入任务。".to_string(),
            },
        );
    }

    Ok(())
}

fn run_typing_job(
    app: AppHandle,
    job_id: u64,
    plan: TypingPlan,
    request: TypingRequest,
    stop: Arc<AtomicBool>,
    global_stop: Arc<AtomicBool>,
) -> Result<(), TypingError> {
    for remaining in (1..=request.start_delay_seconds).rev() {
        if should_stop(&stop, &global_stop) {
            return Ok(());
        }
        emit_status(
            &app,
            TypingStatus::Countdown {
                job_id,
                remaining_seconds: remaining,
            },
        );
        if interruptible_sleep(Duration::from_secs(1), &stop, &global_stop) {
            return Ok(());
        }
    }

    if should_stop(&stop, &global_stop) {
        return Ok(());
    }

    emit_status(
        &app,
        TypingStatus::Started {
            job_id,
            total: plan.total_chars,
        },
    );

    let mut emitter = PlatformKeyboardEmitter::new()?;
    let mut done = 0;

    for action in &plan.actions {
        if should_stop(&stop, &global_stop) {
            return Ok(());
        }

        emitter.emit(action)?;
        if should_stop(&stop, &global_stop) {
            return Ok(());
        }

        done += 1;
        emit_status(
            &app,
            TypingStatus::Progress {
                job_id,
                done,
                total: plan.total_chars,
            },
        );

        let delay = match action {
            TypingAction::Enter => request.line_delay_ms,
            _ => request.char_delay_ms,
        };
        if interruptible_sleep(Duration::from_millis(delay), &stop, &global_stop) {
            return Ok(());
        }
    }

    if should_stop(&stop, &global_stop) {
        return Ok(());
    }

    emit_status(
        &app,
        TypingStatus::Stopped {
            job_id,
            message: format!(
                "输入完成，已输入 {} 个字符，可以继续编辑后再次开始。",
                plan.total_chars
            ),
        },
    );
    Ok(())
}

fn should_stop(stop: &AtomicBool, global_stop: &AtomicBool) -> bool {
    stop.load(Ordering::SeqCst) || global_stop.load(Ordering::SeqCst)
}

fn interruptible_sleep(duration: Duration, stop: &AtomicBool, global_stop: &AtomicBool) -> bool {
    let step = Duration::from_millis(20);
    let mut elapsed = Duration::ZERO;

    while elapsed < duration {
        if should_stop(stop, global_stop) {
            return true;
        }

        let remaining = duration.saturating_sub(elapsed);
        let nap = remaining.min(step);
        thread::sleep(nap);
        elapsed += nap;
    }

    should_stop(stop, global_stop)
}

fn emit_status(app: &AppHandle, status: TypingStatus) {
    let _ = app.emit("typing://status", status);
}

impl TypingPlan {
    fn from_text(text: &str) -> Result<Self, TypingError> {
        let normalized = normalize_text(text);
        if normalized.trim().is_empty() {
            return Err(TypingError::EmptyText);
        }

        let actions = normalized
            .chars()
            .map(|ch| {
                if !is_supported_input_char(ch) {
                    return Err(TypingError::UnsupportedCharacter(ch));
                }

                Ok(match ch {
                    '\n' => TypingAction::Enter,
                    '\t' => TypingAction::Tab,
                    ch => TypingAction::Text(ch),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;

        Ok(Self {
            total_chars: actions.len(),
            actions,
        })
    }
}

fn normalize_text(text: &str) -> String {
    text.trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}

fn is_supported_input_char(ch: char) -> bool {
    matches!(ch, '\t' | '\n' | ' '..='~')
}

trait KeyboardEmitter {
    fn emit(&mut self, action: &TypingAction) -> Result<(), TypingError>;
}

type PlatformKeyboardEmitter = EnigoKeyboardEmitter;

struct EnigoKeyboardEmitter {
    enigo: Enigo,
}

impl EnigoKeyboardEmitter {
    fn new() -> Result<Self, TypingError> {
        let enigo = Enigo::new(&Settings::default())
            .map_err(|error| TypingError::EmitterInit(error.to_string()))?;
        Ok(Self { enigo })
    }
}

#[cfg(not(target_os = "macos"))]
impl KeyboardEmitter for EnigoKeyboardEmitter {
    fn emit(&mut self, action: &TypingAction) -> Result<(), TypingError> {
        match action {
            TypingAction::Text(ch) => self.enigo.text(&ch.to_string()),
            TypingAction::Enter => self.enigo.key(Key::Return, Direction::Click),
            TypingAction::Tab => self.enigo.key(Key::Tab, Direction::Click),
        }
        .map_err(|error| TypingError::Emit(error.to_string()))
    }
}

#[cfg(target_os = "macos")]
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
struct MacKeyStroke {
    keycode: u16,
    shift: bool,
}

#[cfg(target_os = "macos")]
impl KeyboardEmitter for EnigoKeyboardEmitter {
    fn emit(&mut self, action: &TypingAction) -> Result<(), TypingError> {
        match action {
            TypingAction::Text(ch) => {
                if let Some(stroke) = mac_key_stroke(*ch) {
                    self.emit_macos_keycode(stroke.keycode, stroke.shift)
                } else {
                    Err(TypingError::Emit(format!(
                        "macOS/RDP 暂不支持直接输入字符：{ch}"
                    )))
                }
            }
            TypingAction::Enter => self.emit_macos_keycode(36, false),
            TypingAction::Tab => self.emit_macos_keycode(48, false),
        }
    }
}

#[cfg(target_os = "macos")]
impl EnigoKeyboardEmitter {
    fn emit_macos_keycode(&mut self, keycode: u16, shift: bool) -> Result<(), TypingError> {
        if shift {
            self.enigo
                .raw(56, Direction::Press)
                .map_err(|error| TypingError::Emit(error.to_string()))?;
        }

        let result = self
            .enigo
            .raw(keycode, Direction::Click)
            .map_err(|error| TypingError::Emit(error.to_string()));

        if shift {
            self.enigo
                .raw(56, Direction::Release)
                .map_err(|error| TypingError::Emit(error.to_string()))?;
        }

        result
    }
}

#[cfg(target_os = "macos")]
fn mac_key_stroke(ch: char) -> Option<MacKeyStroke> {
    let stroke = match ch {
        'a' => (0, false),
        's' => (1, false),
        'd' => (2, false),
        'f' => (3, false),
        'h' => (4, false),
        'g' => (5, false),
        'z' => (6, false),
        'x' => (7, false),
        'c' => (8, false),
        'v' => (9, false),
        'b' => (11, false),
        'q' => (12, false),
        'w' => (13, false),
        'e' => (14, false),
        'r' => (15, false),
        'y' => (16, false),
        't' => (17, false),
        '1' => (18, false),
        '2' => (19, false),
        '3' => (20, false),
        '4' => (21, false),
        '6' => (22, false),
        '5' => (23, false),
        '=' => (24, false),
        '9' => (25, false),
        '7' => (26, false),
        '-' => (27, false),
        '8' => (28, false),
        '0' => (29, false),
        ']' => (30, false),
        'o' => (31, false),
        'u' => (32, false),
        '[' => (33, false),
        'i' => (34, false),
        'p' => (35, false),
        'l' => (37, false),
        'j' => (38, false),
        '\'' => (39, false),
        'k' => (40, false),
        ';' => (41, false),
        '\\' => (42, false),
        ',' => (43, false),
        '/' => (44, false),
        'n' => (45, false),
        'm' => (46, false),
        '.' => (47, false),
        '`' => (50, false),
        ' ' => (49, false),
        'A'..='Z' => {
            return mac_key_stroke(ch.to_ascii_lowercase()).map(|s| MacKeyStroke {
                keycode: s.keycode,
                shift: true,
            })
        }
        '!' => (18, true),
        '@' => (19, true),
        '#' => (20, true),
        '$' => (21, true),
        '^' => (22, true),
        '%' => (23, true),
        '+' => (24, true),
        '(' => (25, true),
        '&' => (26, true),
        '_' => (27, true),
        '*' => (28, true),
        ')' => (29, true),
        '}' => (30, true),
        '{' => (33, true),
        '"' => (39, true),
        ':' => (41, true),
        '|' => (42, true),
        '<' => (43, true),
        '?' => (44, true),
        '>' => (47, true),
        '~' => (50, true),
        _ => return None,
    };

    Some(MacKeyStroke {
        keycode: stroke.0,
        shift: stroke.1,
    })
}

#[cfg(target_os = "windows")]
fn start_escape_listener() {
    let stop = GLOBAL_STOP
        .get_or_init(|| Arc::new(AtomicBool::new(false)))
        .clone();
    thread::spawn(move || {
        let callback = move |event: rdev::Event| {
            if let rdev::EventType::KeyPress(rdev::Key::Escape) = event.event_type {
                stop.store(true, Ordering::SeqCst);
            }
        };

        if let Err(error) = rdev::listen(callback) {
            eprintln!("global ESC listener unavailable: {error:?}");
        }
    });
}

#[cfg(not(target_os = "windows"))]
fn start_escape_listener() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_bom_and_newlines() {
        assert_eq!(normalize_text("\u{feff}a\r\nb\rc"), "a\nb\nc");
    }

    #[test]
    fn builds_plan_for_mixed_text() {
        let plan = TypingPlan::from_text("Hi A\nB\tC").unwrap();

        assert_eq!(plan.total_chars, 8);
        assert_eq!(plan.actions[0], TypingAction::Text('H'));
        assert_eq!(plan.actions[3], TypingAction::Text('A'));
        assert_eq!(plan.actions[4], TypingAction::Enter);
        assert_eq!(plan.actions[6], TypingAction::Tab);
    }

    #[test]
    fn rejects_empty_text() {
        assert!(matches!(
            TypingPlan::from_text(" \n\t "),
            Err(TypingError::EmptyText)
        ));
    }

    #[test]
    fn stop_flag_is_detected() {
        let local = AtomicBool::new(false);
        let global = AtomicBool::new(false);
        assert!(!should_stop(&local, &global));
        local.store(true, Ordering::SeqCst);
        assert!(should_stop(&local, &global));
    }

    #[test]
    fn accepts_full_supported_character_set() {
        let supported = supported_character_set();
        let plan = TypingPlan::from_text(&supported).unwrap();

        assert_eq!(plan.total_chars, supported.chars().count());
    }

    #[test]
    fn rejects_known_unsupported_characters() {
        for ch in ['中', '，', '。', '？', '！', '“', '”', '—', 'é', '🙂'] {
            assert!(matches!(
                TypingPlan::from_text(&format!("abc{ch}def")),
                Err(TypingError::UnsupportedCharacter(found)) if found == ch
            ));
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn maps_ascii_to_real_macos_keycodes() {
        assert_eq!(
            mac_key_stroke('h'),
            Some(MacKeyStroke {
                keycode: 4,
                shift: false
            })
        );
        assert_eq!(
            mac_key_stroke('H'),
            Some(MacKeyStroke {
                keycode: 4,
                shift: true
            })
        );
        assert_eq!(
            mac_key_stroke('!'),
            Some(MacKeyStroke {
                keycode: 18,
                shift: true
            })
        );
        assert_eq!(mac_key_stroke('你'), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn maps_every_supported_printable_ascii_char_on_macos() {
        for ch in ' '..='~' {
            assert!(
                mac_key_stroke(ch).is_some(),
                "missing macOS key mapping for {ch:?}"
            );
        }
    }

    fn supported_character_set() -> String {
        let mut supported = String::from("\t\n");
        supported.extend(' '..='~');
        supported
    }
}
