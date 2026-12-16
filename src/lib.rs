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
const K_SHADER: &str = "shader_key";
const K_HUB: &str = "hub_key";
const K_I: &str = "hub_i";
const K_Y: &str = "hub_y";
const K_U: &str = "hub_u";
const COLORS: [u32; 6] = [0x55FFFF, 0xFFAA00, 0x55FF55, 0xFF55FF, 0xFFFF55, 0xFF5555];
const ARROWS: [&str; 8] = ["^", "^>", ">", "v>", "v", "<v", "<", "<^"];
const MAX_WP: usize = 60;
const MAX_LINES: usize = 12;
const DOUBLE_TICKS: u64 = 8;
const HUB_TICKS: u64 = 80;
const MSG_TICKS: u64 = 40;

const B_HERE: u32 = 1;
const B_COORDS: u32 = 2;
const L_LIST: u32 = 3;
const B_TOGGLE: u32 = 4;
const B_DELETE: u32 = 5;
const S_LIST: u32 = 20;
const S_APPLY: u32 = 21;
const S_OFF: u32 = 22;
const S_RELOAD: u32 = 23;
const S_OPTIONS: u32 = 24;

#[derive(Clone, Copy, PartialEq)]
enum View {
    Shader,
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
    pack_sel: Option<u32>,
    hint: Option<String>,
    last_pack: String,
    pending_m: Option<u64>,
    hub_until: u64,
    msg: Option<(String, u64)>,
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

    fn say(&mut self, text: String) {
        self.msg = Some((text, self.ticks + MSG_TICKS));
        self.shown.clear();
    }

    fn toggle_shader(&mut self) {
        let cur = ui::shader_pack();
        if cur.is_empty() {
            let packs = ui::shader_packs();
            let target = if packs.contains(&self.last_pack) {
                self.last_pack.clone()
            } else {
                packs.first().cloned().unwrap_or_default()
            };
            if target.is_empty() {
                self.say("Keine Shader-Packs gefunden".to_string());
                return;
            }
            ui::set_shader_pack(&target);
            self.hint = Some(target.clone());
            self.say(format!("Shader an: {target}"));
        } else {
            let _ = storage::set(SHADER_FILE, cur.as_bytes());
            self.last_pack = cur;
            ui::set_shader_pack("");
            self.hint = Some(String::new());
            self.say("Shader aus".to_string());
        }
    }

    fn open_view(&mut self) {
        match self.view {
            View::Shader => self.open_shader(),
            View::Wp => self.open_menu(),
        }
    }

    fn open_shader(&mut self) {
        let packs = ui::shader_packs();
        let active = self.hint.clone().unwrap_or_else(ui::shader_pack);
        let status = if active.is_empty() { "Shader: aus".to_string() } else { format!("Shader: {active}") };
        if self.pack_sel.is_some_and(|i| i as usize >= packs.len()) {
            self.pack_sel = None;
        }
        let mut widgets = vec![Widget::Text(TextWidget { id: 0, text: status, color: 0xFFFFFF })];
        if packs.is_empty() {
            widgets.push(Widget::Text(TextWidget {
                id: 6,
                text: "Keine Shader-Packs im Ordner shaderpacks".to_string(),
                color: 0xAAAAAA,
            }));
        } else {
            let rows: Vec<String> = packs
                .iter()
                .map(|p| format!("{} {}", if *p == active { "[an] " } else { "     " }, p))
                .collect();
            widgets.push(Widget::List(ListWidget { id: S_LIST, rows, selected: self.pack_sel }));
            widgets.push(Widget::Button(ButtonWidget { id: S_APPLY, label: "Auswahl aktivieren".to_string() }));
        }
        widgets.push(Widget::Button(ButtonWidget { id: S_OFF, label: "Shader aus".to_string() }));
        widgets.push(Widget::Button(ButtonWidget { id: S_RELOAD, label: "Neu laden".to_string() }));
        widgets.push(Widget::Button(ButtonWidget { id: S_OPTIONS, label: "Pack-Optionen".to_string() }));
        ui::open_screen(&Screen { title: "Shader".to_string(), widgets });
    }

    fn refresh(&mut self) {
        let mut lines: Vec<(String, u32)> = Vec::new();
        let mut beams: Vec<WorldShape> = Vec::new();
        if let Some((m, until)) = &self.msg {
            if self.ticks < *until {
                lines.push((m.clone(), 0xFFFF55));
            }
        }
        if self.ticks < self.hub_until {
            lines.push(("X-Auswahl:".to_string(), 0xFFFF55));
            lines.push(("I Koordinaten  Y Waypoint  U Menü".to_string(), 0xFFFFFF));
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
                let dist = (dx * dx + dz * dz).sqrt();
                let target = (-dx).atan2(dz).to_degrees();
                let rel = (target - p.yaw as f64 + 540.0).rem_euclid(360.0) - 180.0;
                lines.push((format!("{} {} {}m", w.name, arrow(rel), dist.round() as i64), COLORS[i % COLORS.len()]));
                let cx = w.x as f64 + 0.5;
                let cz = w.z as f64 + 0.5;
                beams.push(WorldShape::Cuboid(WorldBox {
                    min: WorldPos { x: cx - 0.3, y: w.y as f64, z: cz - 0.3 },
                    max: WorldPos { x: cx + 0.3, y: w.y as f64 + 300.0, z: cz + 0.3 },
                    color: 0xFF000000 | COLORS[i % COLORS.len()],
                    width: 3.0,
                }));
                n += 1;
            }
        }
        if lines == self.shown {
            return;
        }
        self.shown = lines.clone();
        render::set_world_shapes(&[], &beams);
        if lines.is_empty() {
            hud::clear();
            return;
        }
        let out: Vec<Line> = lines.into_iter().map(|(text, color)| Line { text, color }).collect();
        hud::set_panel(Corner::TopLeft, &out);
    }
}

impl Mod for Waypoints {
    fn init() -> Result<(Self, Registration), String> {
        input::register_key(K_SHADER, "Shader an/aus (doppelt: Liste)", "key.keyboard.m")?;
        input::register_key(K_HUB, "Schnellauswahl", "key.keyboard.x")?;
        input::register_key(K_I, "Auswahl: Koordinaten", "key.keyboard.i")?;
        input::register_key(K_Y, "Auswahl: Waypoint setzen", "key.keyboard.y")?;
        input::register_key(K_U, "Auswahl: Waypoint-Menü", "key.keyboard.u")?;
        let (wps, coords) = load();
        let last_pack = storage::get(SHADER_FILE).and_then(|v| String::from_utf8(v).ok()).unwrap_or_default();
        Ok((
            Waypoints {
                wps,
                coords,
                sel: None,
                shown: Vec::new(),
                ticks: 0,
                view: View::Wp,
                pack_sel: None,
                hint: None,
                last_pack,
                pending_m: None,
                hub_until: 0,
                msg: None,
            },
            Registration::new().command("wp").on_tick(),
        ))
    }

    fn tick(&mut self, _tick: u64) {
        self.ticks += 1;
        let mut changed = false;
        for event in input::poll() {
            let Event::KeyDown(name) = event else {
                continue;
            };
            let hub_on = self.ticks < self.hub_until;
            match name.as_str() {
                K_SHADER => match self.pending_m {
                    Some(t) if self.ticks - t <= DOUBLE_TICKS => {
                        self.pending_m = None;
                        self.view = View::Shader;
                        self.hint = None;
                        self.open_view();
                    }
                    _ => self.pending_m = Some(self.ticks),
                },
                K_HUB => {
                    self.hub_until = self.ticks + HUB_TICKS;
                    self.shown.clear();
                    changed = true;
                }
                K_I if hub_on => {
                    self.coords = !self.coords;
                    self.save();
                    self.hub_until = 0;
                    let t = format!("Koordinaten: {}", if self.coords { "an" } else { "aus" });
                    self.say(t);
                    changed = true;
                }
                K_Y if hub_on => {
                    self.hub_until = 0;
                    let t = match self.add_here(None) {
                        Ok(n) => format!("Waypoint '{n}' gesetzt"),
                        Err(e) => e,
                    };
                    self.say(t);
                    changed = true;
                }
                K_U if hub_on => {
                    self.hub_until = 0;
                    self.view = View::Wp;
                    self.open_view();
                }
                _ => {}
            }
        }
        if let Some(t) = self.pending_m {
            if self.ticks - t > DOUBLE_TICKS {
                self.pending_m = None;
                self.toggle_shader();
                changed = true;
            }
        }
        if changed || self.ticks % 5 == 0 {
            self.refresh();
        }
    }

    fn command(&mut self, _name: &str, args: &str) -> Result<Option<String>, String> {
        let args = args.trim();
        let (sub, rest) = match args.split_once(' ') {
            Some((a, b)) => (a, b.trim()),
            None => (args, ""),
        };
        match sub {
            "" | "menu" => {
                self.view = View::Wp;
                self.open_view();
                Ok(None)
            }
            "shader" => {
                self.view = View::Shader;
                self.hint = None;
                self.open_view();
                Ok(None)
            }
            "add" => {
                let name = if rest.is_empty() { None } else { Some(rest) };
                let n = self.add_here(name)?;
                Ok(Some(format!("Waypoint '{n}' gesetzt")))
            }
            "del" => {
                let i = self.find(rest).ok_or_else(|| "Waypoint nicht gefunden".to_string())?;
                let w = self.wps.remove(i);
                self.sel = None;
                self.save();
                self.shown.clear();
                Ok(Some(format!("Waypoint '{}' gelöscht", w.name)))
            }
            "toggle" => {
                let i = self.find(rest).ok_or_else(|| "Waypoint nicht gefunden".to_string())?;
                self.wps[i].on = !self.wps[i].on;
                let on = self.wps[i].on;
                self.save();
                self.shown.clear();
                Ok(Some(format!("'{}': {}", self.wps[i].name, if on { "an" } else { "aus" })))
            }
            "coords" => {
                self.coords = !self.coords;
                self.save();
                self.shown.clear();
                Ok(Some(format!("Koordinaten: {}", if self.coords { "an" } else { "aus" })))
            }
            "list" => {
                if self.wps.is_empty() {
                    return Ok(Some("Keine Waypoints".to_string()));
                }
                let names: Vec<String> = self.wps.iter().map(|w| w.name.clone()).collect();
                Ok(Some(names.join(", ")))
            }
            _ => Err("Use /wp, /wp shader, /wp add [name], /wp del <name>, /wp toggle <name>, /wp coords, /wp list".to_string()),
        }
    }

    fn ui_select(&mut self, id: u32, row: u32) {
        match id {
            S_LIST => self.pack_sel = Some(row),
            S_APPLY => {
                if let Some(i) = self.pack_sel {
                    let packs = ui::shader_packs();
                    if let Some(name) = packs.get(i as usize) {
                        ui::set_shader_pack(name);
                        self.hint = Some(name.clone());
                    }
                }
            }
            S_OFF => {
                ui::set_shader_pack("");
                self.hint = Some(String::new());
            }
            S_RELOAD => ui::reload_shader_pack(),
            S_OPTIONS => {
                let _ = ui::open_shader_options();
                return;
            }
            B_HERE => {
                let _ = self.add_here(None);
            }
            B_COORDS => {
                self.coords = !self.coords;
                self.save();
                self.shown.clear();
            }
            L_LIST => self.sel = Some(row),
            B_TOGGLE => {
                if let Some(i) = self.sel {
                    if let Some(w) = self.wps.get_mut(i as usize) {
                        w.on = !w.on;
                        self.save();
                        self.shown.clear();
                    }
                }
            }
            B_DELETE => {
                if let Some(i) = self.sel {
                    if (i as usize) < self.wps.len() {
                        self.wps.remove(i as usize);
                        self.sel = None;
                        self.save();
                        self.shown.clear();
                    }
                }
            }
            _ => return,
        }
        self.open_view();
    }
}

horizon_mod_sdk::export_mod!(Waypoints);
