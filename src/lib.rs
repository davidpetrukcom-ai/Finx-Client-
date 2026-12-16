use horizon_mod_sdk::{
    Mod, Registration, game,
    hud::{self, Corner, Line},
    input::{self, Event},
    render::{self, WorldBox, WorldPos, WorldShape},
    storage,
    ui::{self, ButtonWidget, ListWidget, Screen, TextWidget, Widget},
};

const FILE: &str = "waypoints.txt";
const SHADER_FILE: &str = "shader.txt";
const SLOTS_FILE: &str = "slots.txt";
const K_SHADER: &str = "shader_key";
const K_MENU: &str = "menu_key";
const COLORS: [u32; 6] = [0x55FFFF, 0xFFAA00, 0x55FF55, 0xFF55FF, 0xFFFF55, 0xFF5555];
const ARROWS: [&str; 8] = ["^", "^>", ">", "v>", "v", "<v", "<", "<^"];
const MAX_WP: usize = 60;
const MAX_LINES: usize = 12;
const DOUBLE_TICKS: u64 = 8;
const MSG_TICKS: u64 = 40;

const ID_ASSIGN: u32 = 5;
const ID_BACK: u32 = 30;
const B_HERE: u32 = 40;
const B_COORDS: u32 = 41;
const L_LIST: u32 = 42;
const B_TOGGLE: u32 = 43;
const B_DELETE: u32 = 44;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Off,
    ShaderToggle,
    ShaderList,
    ShaderReload,
    Coords,
    WpHere,
    WpMenu,
}

const ACTS: [Act; 7] = [
    Act::Off,
    Act::ShaderToggle,
    Act::ShaderList,
    Act::ShaderReload,
    Act::Coords,
    Act::WpHere,
    Act::WpMenu,
];

impl Act {
    fn label(self) -> &'static str {
        match self {
            Act::Off => "(leer)",
            Act::ShaderToggle => "Shader an/aus",
            Act::ShaderList => "Shader-Liste öffnen",
            Act::ShaderReload => "Shader neu laden",
            Act::Coords => "Koordinaten an/aus",
            Act::WpHere => "Waypoint hier setzen",
            Act::WpMenu => "Waypoint-Menü",
        }
    }

    fn code(self) -> &'static str {
        match self {
            Act::Off => "off",
            Act::ShaderToggle => "toggle",
            Act::ShaderList => "list",
            Act::ShaderReload => "reload",
            Act::Coords => "coords",
            Act::WpHere => "here",
            Act::WpMenu => "wpmenu",
        }
    }

    fn from_code(c: &str) -> Act {
        match c {
            "toggle" => Act::ShaderToggle,
            "list" => Act::ShaderList,
            "reload" => Act::ShaderReload,
            "coords" => Act::Coords,
            "here" => Act::WpHere,
            "wpmenu" => Act::WpMenu,
            _ => Act::Off,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    Quick,
    AssignSlot,
    AssignAct(usize),
    Wp,
}

struct Wp {
    name: String,
    x: i32,
    y: i32,
    z: i32,
    dim: String,
    on: bool,
}

struct Waypoints {
    wps: Vec<Wp>,
    coords: bool,
    sel: Option<u32>,
    shown: Vec<(String, u32)>,
    ticks: u64,
    view: View,
    last_pack: String,
    pending_m: Option<u64>,
    msg: Option<(String, u64)>,
    slots: [Act; 4],
    note: String,
}

fn load_slots() -> [Act; 4] {
    let mut slots = [Act::ShaderToggle, Act::ShaderList, Act::Coords, Act::ShaderReload];
    if let Some(text) = storage::get(SLOTS_FILE).and_then(|v| String::from_utf8(v).ok()) {
        for (i, c) in text.trim().split(',').take(4).enumerate() {
            slots[i] = Act::from_code(c.trim());
        }
    }
    slots
}

fn clean(s: &str) -> String {
    let t: String = s.chars().map(|c| if c == '|' || c.is_control() { '_' } else { c }).collect();
    let t: String = t.trim().chars().take(24).collect();
    if t.is_empty() { "WP".to_string() } else { t }
}

fn fl(v: f64) -> i64 {
    v.floor() as i64
}

fn facing(yaw: f32) -> &'static str {
    let y = (yaw as f64).rem_euclid(360.0);
    let i = (((y + 45.0) / 90.0).floor() as i64).rem_euclid(4);
    ["S", "W", "N", "E"][i as usize]
}

fn arrow(rel: f64) -> &'static str {
    let i = (((rel + 22.5) / 45.0).floor() as i64).rem_euclid(8);
    ARROWS[i as usize]
}

fn short_dim(d: &str) -> &str {
    d.strip_prefix("minecraft:").unwrap_or(d)
}

fn load() -> (Vec<Wp>, bool) {
    let mut wps = Vec::new();
    let mut coords = true;
    if let Some(text) = storage::get(FILE).and_then(|v| String::from_utf8(v).ok()) {
        for line in text.lines() {
            if let Some(v) = line.strip_prefix("coords=") {
                coords = v.trim() == "1";
                continue;
            }
            let p: Vec<&str> = line.split('|').collect();
            if p.len() != 6 {
                continue;
            }
            let (Ok(x), Ok(y), Ok(z)) = (p[1].parse::<i32>(), p[2].parse::<i32>(), p[3].parse::<i32>()) else {
                continue;
            };
            wps.push(Wp { name: clean(p[0]), x, y, z, dim: p[4].to_string(), on: p[5] == "1" });
            if wps.len() >= MAX_WP {
                break;
            }
        }
    }
    (wps, coords)
}

impl Waypoints {
    fn save(&self) {
        let mut out = format!("coords={}\n", u8::from(self.coords));
        for w in &self.wps {
            out.push_str(&format!("{}|{}|{}|{}|{}|{}\n", w.name, w.x, w.y, w.z, w.dim, u8::from(w.on)));
        }
        let _ = storage::set(FILE, out.as_bytes());
    }

    fn add_here(&mut self, name: Option<&str>) -> Result<String, String> {
        let Some(p) = game::get_player() else {
            return Err("Du bist in keiner Welt".to_string());
        };
        if self.wps.len() >= MAX_WP {
            return Err(format!("Maximal {MAX_WP} Waypoints"));
        }
        let base = match name {
            Some(n) => clean(n),
            None => format!("WP{}", self.wps.len() + 1),
        };
        let mut name = base.clone();
        let mut n = 2;
        while self.wps.iter().any(|w| w.name == name) {
            name = format!("{base}{n}");
            n += 1;
        }
        self.wps.push(Wp {
            name: name.clone(),
            x: fl(p.x) as i32,
            y: fl(p.y) as i32,
            z: fl(p.z) as i32,
            dim: p.dimension,
            on: true,
        });
        self.save();
        self.shown.clear();
        Ok(name)
    }

    fn find(&self, name: &str) -> Option<usize> {
        self.wps.iter().position(|w| w.name.eq_ignore_ascii_case(name.trim()))
    }

    fn open_menu(&mut self) {
        if self.sel.is_some_and(|i| i as usize >= self.wps.len()) {
            self.sel = None;
        }
        let pos = match game::get_player() {
            Some(p) => format!("Position: {} {} {}", fl(p.x), fl(p.y), fl(p.z)),
            None => "Position: -".to_string(),
        };
        let mut widgets = vec![
            Widget::Text(TextWidget { id: 0, text: pos, color: 0xFFFFFF }),
            Widget::Button(ButtonWidget { id: B_HERE, label: "Hier Waypoint setzen".to_string() }),
            Widget::Button(ButtonWidget {
                id: B_COORDS,
                label: format!("Koordinaten im HUD: {}", if self.coords { "An" } else { "Aus" }),
            }),
        ];
        if self.wps.is_empty() {
            widgets.push(Widget::Text(TextWidget { id: 6, text: "Noch keine Waypoints".to_string(), color: 0xAAAAAA }));
        } else {
            let rows: Vec<String> = self
                .wps
                .iter()
                .map(|w| {
                    format!("{} {}  ({} {} {})", if w.on { "[an] " } else { "[aus]" }, w.name, w.x, w.y, w.z)
                })
                .collect();
            widgets.push(Widget::List(ListWidget { id: L_LIST, rows, selected: self.sel }));
            widgets.push(Widget::Button(ButtonWidget { id: B_TOGGLE, label: "Auswahl an/aus".to_string() }));
            widgets.push(Widget::Button(ButtonWidget { id: B_DELETE, label: "Auswahl löschen".to_string() }));
        }
        ui::open_screen(&Screen { title: "Waypoints".to_string(), widgets });
    }

    fn save_slots(&self) {
        let codes: Vec<&str> = self.slots.iter().map(|a| a.code()).collect();
        let _ = storage::set(SLOTS_FILE, codes.join(",").as_bytes());
    }

    fn say(&mut self, text: String) {
        self.msg = Some((text, self.ticks + MSG_TICKS));
        self.shown.clear();
    }

    fn toggle_shader(&mut self) -> String {
        let cur = ui::shader_pack();
        if cur.is_empty() {
            let packs = ui::shader_packs();
            let target = if packs.contains(&self.last_pack) {
                self.last_pack.clone()
            } else {
                packs.first().cloned().unwrap_or_default()
            };
            if target.is_empty() {
                return "Keine Shader-Packs gefunden".to_string();
            }
            ui::set_shader_pack(&target);
            format!("Shader an: {target}")
        } else {
            let _ = storage::set(SHADER_FILE, cur.as_bytes());
            self.last_pack = cur;
            ui::set_shader_pack("");
            "Shader aus".to_string()
        }
    }

    fn run_action(&mut self, a: Act) -> (String, bool) {
        match a {
            Act::Off => (String::new(), false),
            Act::ShaderToggle => (self.toggle_shader(), false),
            Act::ShaderList => {
                ui::open_shader_packs();
                (String::new(), true)
            }
            Act::ShaderReload => {
                ui::reload_shader_pack();
                ("Shader neu geladen".to_string(), false)
            }
            Act::Coords => {
                self.coords = !self.coords;
                self.save();
                (format!("Koordinaten: {}", if self.coords { "an" } else { "aus" }), false)
            }
            Act::WpHere => {
                let t = match self.add_here(None) {
                    Ok(n) => format!("Waypoint '{n}' gesetzt"),
                    Err(e) => e,
                };
                (t, false)
            }
            Act::WpMenu => {
                self.view = View::Wp;
                self.open_view();
                (String::new(), true)
            }
        }
    }

    fn open_view(&mut self) {
        match self.view {
            View::Quick => self.open_quick(),
            View::AssignSlot => self.open_assign_slot(),
            View::AssignAct(slot) => self.open_assign_act(slot),
            View::Wp => self.open_menu(),
        }
    }

    fn open_quick(&mut self) {
        let status = if self.note.is_empty() { "Tippe auf eine Funktion".to_string() } else { self.note.clone() };
        let mut widgets = vec![Widget::Text(TextWidget { id: 0, text: status, color: 0xFFFFFF })];
        for (i, a) in self.slots.iter().enumerate() {
            widgets.push(Widget::Button(ButtonWidget { id: 1 + i as u32, label: format!("{}: {}", i + 1, a.label()) }));
        }
        widgets.push(Widget::Button(ButtonWidget { id: ID_ASSIGN, label: "Belegen ...".to_string() }));
        ui::open_screen(&Screen { title: "Dass Finx Client".to_string(), widgets });
    }

    fn open_assign_slot(&mut self) {
        let mut widgets = vec![Widget::Text(TextWidget { id: 0, text: "Welchen Platz belegen?".to_string(), color: 0xFFFFFF })];
        for (i, a) in self.slots.iter().enumerate() {
            widgets.push(Widget::Button(ButtonWidget { id: 10 + i as u32, label: format!("Platz {}: {}", i + 1, a.label()) }));
        }
        widgets.push(Widget::Button(ButtonWidget { id: ID_BACK, label: "Zurück".to_string() }));
        ui::open_screen(&Screen { title: "Belegen".to_string(), widgets });
    }

    fn open_assign_act(&mut self, slot: usize) {
        let mut widgets = vec![Widget::Text(TextWidget {
            id: 0,
            text: format!("Platz {}: was soll er tun?", slot + 1),
            color: 0xFFFFFF,
        })];
        for (j, a) in ACTS.iter().enumerate() {
            widgets.push(Widget::Button(ButtonWidget { id: 20 + j as u32, label: a.label().to_string() }));
        }
        widgets.push(Widget::Button(ButtonWidget { id: ID_BACK, label: "Zurück".to_string() }));
        ui::open_screen(&Screen { title: "Belegen".to_string(), widgets });
    }

    fn refresh(&mut self) {
        let mut lines: Vec<(String, u32)> = Vec::new();
        let mut beams: Vec<WorldShape> = Vec::new();
        if let Some((m, until)) = &self.msg {
            if self.ticks < *until {
                lines.push((m.clone(), 0xFFFF55));
            }
        }
        if let Some(p) = game::get_player() {
            if self.coords {
                lines.push((format!("XYZ {} {} {}", fl(p.x), fl(p.y), fl(p.z)), 0xFFFFFF));
                lines.push((format!("{} | {}", facing(p.yaw), short_dim(&p.dimension)), 0xAAAAAA));
            }
            let mut n = 0;
            for (i, w) in self.wps.iter().enumerate() {
                if !w.on || w.dim != p.dimension {
                    continue;
                }
                if n >= MAX_LINES {
                    break;
                }
                let dx = w.x as f64 + 0.5 - p.x;
                let dz = w.z as f64 + 0.5 - p.z;
                let dist = (dx * dx
