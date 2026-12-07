//! Host-side keyboard / combo / macro (SS FeizVKB equivalent via uinput).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, BusType, EventType, InputEvent, InputId, KeyCode};
use serde_json::{json, Value};
use tracing::warn;

/// Onboard key slot → report button name.
fn key_id_to_report(id: u8) -> Option<&'static str> {
    Some(match id {
        0 => "hat_up",
        1 => "hat_right",
        2 => "hat_down",
        3 => "hat_left",
        4 => "a",
        5 => "b",
        6 => "select",
        7 => "x",
        8 => "y",
        9 => "start",
        10 => "lb",
        11 => "rb",
        12 => "lt",
        13 => "rt",
        14 => "ls",
        15 => "rs",
        16 => "c",
        17 => "z",
        18 => "m1",
        19 => "m2",
        20 => "m3",
        21 => "m4",
        24 | 27 => "guide",
        25 => "fn",
        _ => return None,
    })
}

const KEY_CHOICES: &[(&str, KeyCode)] = &[
    ("KEY_A", KeyCode::KEY_A),
    ("KEY_B", KeyCode::KEY_B),
    ("KEY_C", KeyCode::KEY_C),
    ("KEY_D", KeyCode::KEY_D),
    ("KEY_E", KeyCode::KEY_E),
    ("KEY_F", KeyCode::KEY_F),
    ("KEY_G", KeyCode::KEY_G),
    ("KEY_H", KeyCode::KEY_H),
    ("KEY_I", KeyCode::KEY_I),
    ("KEY_J", KeyCode::KEY_J),
    ("KEY_K", KeyCode::KEY_K),
    ("KEY_L", KeyCode::KEY_L),
    ("KEY_M", KeyCode::KEY_M),
    ("KEY_N", KeyCode::KEY_N),
    ("KEY_O", KeyCode::KEY_O),
    ("KEY_P", KeyCode::KEY_P),
    ("KEY_Q", KeyCode::KEY_Q),
    ("KEY_R", KeyCode::KEY_R),
    ("KEY_S", KeyCode::KEY_S),
    ("KEY_T", KeyCode::KEY_T),
    ("KEY_U", KeyCode::KEY_U),
    ("KEY_V", KeyCode::KEY_V),
    ("KEY_W", KeyCode::KEY_W),
    ("KEY_X", KeyCode::KEY_X),
    ("KEY_Y", KeyCode::KEY_Y),
    ("KEY_Z", KeyCode::KEY_Z),
    ("KEY_1", KeyCode::KEY_1),
    ("KEY_2", KeyCode::KEY_2),
    ("KEY_3", KeyCode::KEY_3),
    ("KEY_4", KeyCode::KEY_4),
    ("KEY_5", KeyCode::KEY_5),
    ("KEY_6", KeyCode::KEY_6),
    ("KEY_7", KeyCode::KEY_7),
    ("KEY_8", KeyCode::KEY_8),
    ("KEY_9", KeyCode::KEY_9),
    ("KEY_0", KeyCode::KEY_0),
    ("KEY_SPACE", KeyCode::KEY_SPACE),
    ("KEY_ENTER", KeyCode::KEY_ENTER),
    ("KEY_TAB", KeyCode::KEY_TAB),
    ("KEY_ESC", KeyCode::KEY_ESC),
    ("KEY_BACKSPACE", KeyCode::KEY_BACKSPACE),
    ("KEY_LEFTSHIFT", KeyCode::KEY_LEFTSHIFT),
    ("KEY_LEFTCTRL", KeyCode::KEY_LEFTCTRL),
    ("KEY_LEFTALT", KeyCode::KEY_LEFTALT),
    ("KEY_LEFTMETA", KeyCode::KEY_LEFTMETA),
    ("KEY_UP", KeyCode::KEY_UP),
    ("KEY_DOWN", KeyCode::KEY_DOWN),
    ("KEY_LEFT", KeyCode::KEY_LEFT),
    ("KEY_RIGHT", KeyCode::KEY_RIGHT),
    ("KEY_F1", KeyCode::KEY_F1),
    ("KEY_F2", KeyCode::KEY_F2),
    ("KEY_F3", KeyCode::KEY_F3),
    ("KEY_F4", KeyCode::KEY_F4),
    ("KEY_F5", KeyCode::KEY_F5),
    ("KEY_F6", KeyCode::KEY_F6),
    ("KEY_F7", KeyCode::KEY_F7),
    ("KEY_F8", KeyCode::KEY_F8),
    ("KEY_F9", KeyCode::KEY_F9),
    ("KEY_F10", KeyCode::KEY_F10),
    ("KEY_F11", KeyCode::KEY_F11),
    ("KEY_F12", KeyCode::KEY_F12),
];

fn key_code(name: &str) -> Option<KeyCode> {
    KEY_CHOICES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, c)| *c)
}

fn default_actions_path() -> PathBuf {
    let root = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            dirs_next_home()
                .map(|h| h.join(".config"))
                .unwrap_or_else(|| PathBuf::from("/tmp"))
        });
    root.join("flydigi-vader4d/button_actions.json")
}

fn dirs_next_home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

#[derive(Clone)]
struct Action {
    mode: String,
    keys: Vec<String>,
    trigger: String,
    steps: Vec<MacroStep>,
}

#[derive(Clone)]
struct MacroStep {
    keys: Vec<String>,
    hold_ms: u64,
    delay_ms: u64,
}

pub struct ActionPlayer {
    path: PathBuf,
    actions: HashMap<String, Action>,
    kb: Option<VirtualDevice>,
    pressed: HashMap<String, bool>,
    macro_stop: Arc<Mutex<bool>>,
}

impl ActionPlayer {
    pub fn new() -> Self {
        let mut p = Self {
            path: default_actions_path(),
            actions: HashMap::new(),
            kb: None,
            pressed: HashMap::new(),
            macro_stop: Arc::new(Mutex::new(false)),
        };
        p.load();
        p
    }

    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    pub fn actions_json(&self) -> Value {
        let mut map = serde_json::Map::new();
        for (k, a) in &self.actions {
            let mut obj = json!({
                "mode": a.mode,
                "keys": a.keys,
                "trigger": a.trigger,
            });
            if !a.steps.is_empty() {
                obj["steps"] = Value::Array(
                    a.steps
                        .iter()
                        .map(|s| {
                            json!({
                                "keys": s.keys,
                                "hold_ms": s.hold_ms,
                                "delay_ms": s.delay_ms,
                            })
                        })
                        .collect(),
                );
            }
            map.insert(k.clone(), obj);
        }
        json!(map)
    }

    pub fn keyboard_choices_json() -> Value {
        Value::Array(
            KEY_CHOICES
                .iter()
                .map(|(n, _)| json!(*n))
                .collect(),
        )
    }

    pub fn load(&mut self) {
        self.actions.clear();
        let Ok(text) = fs::read_to_string(&self.path) else {
            return;
        };
        let Ok(v) = serde_json::from_str::<Value>(&text) else {
            return;
        };
        let src = v.get("actions").unwrap_or(&v);
        let Some(obj) = src.as_object() else {
            return;
        };
        for (k, act) in obj {
            if let Some(a) = parse_action(act) {
                self.actions.insert(k.clone(), a);
            }
        }
    }

    pub fn save(&mut self, actions: &Value) -> Result<(), String> {
        let Some(obj) = actions.as_object() else {
            return Err("actions must be an object".into());
        };
        self.actions.clear();
        for (k, act) in obj {
            if act.is_null() || (act.as_object().is_some_and(|o| o.is_empty())) {
                continue;
            }
            if let Some(a) = parse_action(act) {
                self.actions.insert(k.clone(), a);
            }
        }
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir: {e}"))?;
        }
        let body = json!({"actions": self.actions_json()});
        fs::write(
            &self.path,
            serde_json::to_string_pretty(&body).unwrap_or_default() + "\n",
        )
        .map_err(|e| format!("write: {e}"))?;
        Ok(())
    }

    pub fn overlay_report_names(&self) -> HashSet<&'static str> {
        let mut out = HashSet::new();
        for (kid, act) in &self.actions {
            if !matches!(act.mode.as_str(), "keyboard" | "combo" | "macro") {
                continue;
            }
            let Ok(id) = kid.parse::<u8>() else {
                continue;
            };
            if let Some(name) = key_id_to_report(id) {
                out.insert(name);
            }
        }
        out
    }

    fn ensure_keyboard(&mut self) -> io::Result<&mut VirtualDevice> {
        if self.kb.is_none() {
            let mut keys = AttributeSet::<KeyCode>::new();
            for (_, code) in KEY_CHOICES {
                keys.insert(*code);
            }
            let id = InputId::new(BusType::BUS_USB, 0x04b4, 0x2412, 0x0111);
            let kb = VirtualDevice::builder()?
                .name("Flydigi Vader 4 Pro Keyboard")
                .input_id(id)
                .with_keys(&keys)?
                .build()?;
            self.kb = Some(kb);
        }
        Ok(self.kb.as_mut().unwrap())
    }

    pub fn on_report(
        &mut self,
        buttons: &std::collections::BTreeMap<&'static str, bool>,
        hat_x: i8,
        hat_y: i8,
        lt: u8,
        rt: u8,
    ) {
        let mut state: HashMap<String, bool> = buttons
            .iter()
            .map(|(k, v)| ((*k).to_string(), *v))
            .collect();
        state.insert("hat_up".into(), hat_y < 0);
        state.insert("hat_down".into(), hat_y > 0);
        state.insert("hat_left".into(), hat_x < 0);
        state.insert("hat_right".into(), hat_x > 0);
        state.insert("lt".into(), lt > 32);
        state.insert("rt".into(), rt > 32);

        let snapshot: Vec<(String, Action)> = self
            .actions
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();

        for (kid_s, act) in snapshot {
            if !matches!(act.mode.as_str(), "keyboard" | "combo" | "macro") {
                continue;
            }
            let Ok(id) = kid_s.parse::<u8>() else {
                continue;
            };
            let Some(report) = key_id_to_report(id) else {
                continue;
            };
            let down = state.get(report).copied().unwrap_or(false);
            let was = self.pressed.get(report).copied().unwrap_or(false);
            if down == was {
                continue;
            }
            self.pressed.insert(report.to_string(), down);
            if act.mode == "macro" {
                if down {
                    self.start_macro(&act);
                } else if act.trigger == "hold" {
                    if let Ok(mut s) = self.macro_stop.lock() {
                        *s = true;
                    }
                }
            } else if !act.keys.is_empty() {
                let _ = self.tap_chord(&act.keys, down);
            }
        }
    }

    fn tap_chord(&mut self, key_names: &[String], down: bool) -> io::Result<()> {
        let codes: Vec<KeyCode> = key_names.iter().filter_map(|n| key_code(n)).collect();
        if codes.is_empty() {
            return Ok(());
        }
        let kb = self.ensure_keyboard()?;
        if down {
            for c in &codes {
                kb.emit(&[InputEvent::new(EventType::KEY.0, c.code(), 1)])?;
            }
        } else {
            for c in codes.iter().rev() {
                kb.emit(&[InputEvent::new(EventType::KEY.0, c.code(), 0)])?;
            }
        }
        Ok(())
    }

    fn start_macro(&mut self, act: &Action) {
        if let Ok(mut s) = self.macro_stop.lock() {
            *s = true;
        }
        thread::sleep(Duration::from_millis(20));
        if let Ok(mut s) = self.macro_stop.lock() {
            *s = false;
        }
        let stop = Arc::clone(&self.macro_stop);
        let steps = act.steps.clone();
        let trigger = act.trigger.clone();
        // Dedicated keyboard for the macro thread.
        let kb = match make_keyboard() {
            Ok(k) => k,
            Err(e) => {
                warn!(error = %e, "macro keyboard");
                return;
            }
        };
        let kb = Arc::new(Mutex::new(kb));
        thread::spawn(move || {
            let loop_mode = trigger == "hold" || trigger == "toggle";
            loop {
                if stop.lock().map(|s| *s).unwrap_or(true) {
                    return;
                }
                for step in &steps {
                    if stop.lock().map(|s| *s).unwrap_or(true) {
                        return;
                    }
                    chord(&kb, &step.keys, true);
                    if step.hold_ms > 0 {
                        thread::sleep(Duration::from_millis(step.hold_ms));
                    }
                    chord(&kb, &step.keys, false);
                    if step.delay_ms > 0 {
                        thread::sleep(Duration::from_millis(step.delay_ms));
                    }
                }
                if !loop_mode {
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
        });
    }
}

fn make_keyboard() -> io::Result<VirtualDevice> {
    let mut keys = AttributeSet::<KeyCode>::new();
    for (_, code) in KEY_CHOICES {
        keys.insert(*code);
    }
    let id = InputId::new(BusType::BUS_USB, 0x04b4, 0x2412, 0x0111);
    VirtualDevice::builder()?
        .name("Flydigi Vader 4 Pro Keyboard")
        .input_id(id)
        .with_keys(&keys)?
        .build()
}

fn chord(kb: &Arc<Mutex<VirtualDevice>>, key_names: &[String], down: bool) {
    let codes: Vec<KeyCode> = key_names.iter().filter_map(|n| key_code(n)).collect();
    let Ok(mut kb) = kb.lock() else {
        return;
    };
    let val = i32::from(down);
    for c in &codes {
        let _ = kb.emit(&[InputEvent::new(EventType::KEY.0, c.code(), val)]);
    }
}

fn parse_action(v: &Value) -> Option<Action> {
    let mode = v.get("mode")?.as_str()?.to_string();
    let keys: Vec<String> = v
        .get("keys")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let trigger = v
        .get("trigger")
        .and_then(Value::as_str)
        .unwrap_or("once")
        .to_string();
    let mut steps: Vec<MacroStep> = v
        .get("steps")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|s| MacroStep {
                    keys: s
                        .get("keys")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default(),
                    hold_ms: s.get("hold_ms").and_then(Value::as_u64).unwrap_or(50),
                    delay_ms: s.get("delay_ms").and_then(Value::as_u64).unwrap_or(50),
                })
                .collect()
        })
        .unwrap_or_default();
    // UI shortcut: mode=macro with keys only → one tap step.
    if mode == "macro" && steps.is_empty() && !keys.is_empty() {
        let hold_ms = v.get("hold_ms").and_then(Value::as_u64).unwrap_or(50);
        let delay_ms = v.get("delay_ms").and_then(Value::as_u64).unwrap_or(50);
        steps.push(MacroStep {
            keys: keys.clone(),
            hold_ms,
            delay_ms,
        });
    }
    Some(Action {
        mode,
        keys,
        trigger,
        steps,
    })
}
