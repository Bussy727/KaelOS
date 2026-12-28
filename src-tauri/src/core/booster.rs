//! Sesión del Game Booster: lo que se cambia mientras hay un juego abierto y se
//! deshace al cerrarlo. Los ajustes pasan por el flujo normal (respaldo antes de
//! escribir) y los servicios solo se **detienen**: su tipo de inicio no cambia,
//! así que un reinicio los devuelve a la normalidad aunque la app no llegue a
//! hacerlo. Lo pendiente de deshacer se anota en disco *antes* de tocar nada.

use crate::core::timer;
use crate::core::backup::{BackupEngine, Target};
use crate::core::hardware::HardwareProfile;
use crate::core::platform::process::{ABOVE_NORMAL_PRIORITY, NORMAL_PRIORITY};
use crate::core::settings::{write_atomic, BoosterSettings};
use crate::core::tweaks::catalog::{self, TweakState};
use crate::core::tweaks::{ApplyOutcome, RiskLevel};
use crate::core::watcher::{GameSource, Running};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const JOURNAL: &str = "booster_session.json";

/// Preferencias duraderas de los perfiles que no tienen sentido durante una
/// partida: surten efecto al volver a iniciar sesión o al apagar, o no influyen
/// en el juego. Activarlas y deshacerlas en cada sesión solo confundiría.
pub(crate) const NOT_PER_SESSION: [&str; 7] = [
    "storage.trim.ensure",
    "power.boot.fast_startup",
    "input.mouse.acceleration",
    "input.sticky_keys.shortcut",
    "privacy.advertising_id.disable",
    "privacy.content_delivery.suggestions",
    "privacy.search.web_suggestions",
];
/// Revisiones seguidas sin juego antes de cerrar la sesión (reinicios del juego).
const GRACE_TICKS: u8 = 2;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceOption {
    pub name: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub warning: Option<&'static str>,
    pub anticheat_safe: bool,
}

/// Lista cerrada de servicios que se pueden pausar. Ningún anti-cheat.
pub const SERVICES: [ServiceOption; 4] = [
    ServiceOption {
        name: "DiagTrack",
        label: "Telemetría de diagnóstico",
        description: "Deja de enviar datos de diagnóstico mientras juegas.",
        warning: None,
        anticheat_safe: true,
    },
    ServiceOption {
        name: "WSearch",
        label: "Windows Search",
        description: "Pausa la indexación de archivos en segundo plano.",
        warning: Some("La búsqueda del menú Inicio y de Outlook será incompleta durante la partida."),
        anticheat_safe: false,
    },
    ServiceOption {
        name: "SysMain",
        label: "SysMain (Superfetch)",
        description: "Pausa la precarga de programas en memoria.",
        warning: Some("Al volver, las aplicaciones pueden tardar un poco más en abrir."),
        anticheat_safe: false,
    },
    ServiceOption {
        name: "BITS",
        label: "Transferencias en segundo plano (BITS)",
        description: "Pausa descargas en segundo plano, incluidas las de Windows Update.",
        warning: Some("Las actualizaciones no avanzan hasta que cierres el juego."),
        anticheat_safe: false,
    },
];

fn service_owner(name: &str) -> String {
    format!("booster.service.{name}")
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Journal {
    tweaks: Vec<String>,
    services: Vec<String>,
}

impl Journal {
    fn is_empty(&self) -> bool {
        self.tweaks.is_empty() && self.services.is_empty()
    }
}

struct Boosted {
    pid: u32,
    game: String,
}

struct Session {
    games: Vec<String>,
    boosted: Vec<Boosted>,
    /// Procesos ya intentados: un acceso denegado no se reintenta.
    attempted: HashSet<u32>,
    notes: Vec<String>,
    /// Esta sesión pidió el temporizador fino y debe soltarlo al terminar.
    holds_timer: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub games: Vec<String>,
    pub tweaks: Vec<String>,
    pub services: Vec<String>,
    pub boosted: usize,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EndReport {
    pub restored: usize,
    pub failed: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// Empezó una partida; `purge` pide vaciar la lista en espera.
    Started { games: Vec<String>, tweaks: usize, services: usize, purge: bool },
    Ended(EndReport),
}

pub struct Context<'a> {
    pub backup: &'a BackupEngine,
    pub hw: &'a HardwareProfile,
    pub elevated: bool,
    pub settings: &'a BoosterSettings,
}

#[derive(Default)]
pub struct Booster {
    journal_path: Option<PathBuf>,
    journal: Journal,
    session: Option<Session>,
    misses: u8,
}

impl Booster {
    /// Recupera lo que una sesión anterior dejara sin deshacer.
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(JOURNAL);
        let journal = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { journal_path: Some(path), journal, ..Self::default() }
    }

    pub fn in_memory() -> Self {
        Self::default()
    }

    fn save(&self) -> Result<(), String> {
        let Some(path) = &self.journal_path else { return Ok(()) };
        if self.journal.is_empty() {
            return match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            };
        }
        let bytes = serde_json::to_vec(&self.journal).map_err(|e| e.to_string())?;
        write_atomic(path, &bytes).map_err(|e| e.to_string())
    }

    pub fn view(&self) -> Option<SessionView> {
        self.session.as_ref().map(|s| SessionView {
            games: s.games.clone(),
            tweaks: self.journal.tweaks.clone(),
            services: self.journal.services.clone(),
            boosted: s.boosted.len(),
            notes: s.notes.clone(),
        })
    }

    /// Hay cambios de una sesión anterior sin deshacer y ninguna sesión abierta.
    pub fn has_leftovers(&self) -> bool {
        self.session.is_none() && !self.journal.is_empty()
    }

    /// El usuario ha decidido sobre estos ajustes a mano: la sesión ya no los
    /// deshará al terminar.
    pub fn disown(&mut self, tweak_ids: &[&str]) {
        let before = self.journal.tweaks.len();
        self.journal.tweaks.retain(|t| !tweak_ids.contains(&t.as_str()));
        if self.journal.tweaks.len() != before {
            let _ = self.save();
        }
    }

    /// Tras «Restaurar todo» no queda nada de la sesión.
    pub fn disown_all(&mut self) {
        self.journal = Journal::default();
        let _ = self.save();
    }

    pub fn tick(&mut self, running: &[Running], ctx: &Context) -> Option<Event> {
        if !ctx.settings.enabled {
            return self.session.is_some().then(|| Event::Ended(self.end(ctx.backup)));
        }
        if running.is_empty() {
            self.session.as_ref()?;
            self.misses += 1;
            return (self.misses >= GRACE_TICKS).then(|| Event::Ended(self.end(ctx.backup)));
        }
        self.misses = 0;
        let started = self.session.is_none();
        if started {
            self.start(ctx);
        }
        self.follow(running, ctx);
        started.then(|| {
            let games = self.session.as_ref().map(|s| s.games.clone()).unwrap_or_default();
            Event::Started {
                games,
                tweaks: self.journal.tweaks.len(),
                services: self.journal.services.len(),
                purge: ctx.settings.purge_standby && ctx.elevated,
            }
        })
    }

    /// Qué se puede cambiar ahora mismo: solo lo que no esté ya aplicado.
    fn plan(ctx: &Context) -> Result<(Vec<&'static str>, Vec<&'static str>), String> {
        let tweaks = match ctx.settings.session_tweaks {
            // Las reglas anti-cheat se vuelven a imponer aquí: un error en el JSON no cuela nada.
            true => catalog::list(ctx.backup, ctx.hw)
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter(|v| v.booster && v.risk == RiskLevel::Safe && v.anticheat_safe)
                .filter(|v| !v.needs_reboot && !v.has_backup && !NOT_PER_SESSION.contains(&v.id))
                .filter(|v| v.state == TweakState::Available && v.blocked_reason.is_none())
                .filter(|v| ctx.elevated || !v.requires_admin)
                .map(|v| v.id)
                .collect(),
            false => Vec::new(),
        };
        let mut services = Vec::new();
        for option in SERVICES.iter().filter(|o| ctx.elevated && ctx.settings.paused_services.iter().any(|n| n == o.name)) {
            let config = ctx.backup.system().service_config(option.name).map_err(|e| e.to_string())?;
            let owned = ctx.backup.active_snapshot(&target(option.name)).map_err(|e| e.to_string())?;
            if config.is_some_and(|c| c.running) && owned.is_none() {
                services.push(option.name);
            }
        }
        Ok((tweaks, services))
    }

    fn start(&mut self, ctx: &Context) {
        let mut session = Session { games: Vec::new(), boosted: Vec::new(), attempted: HashSet::new(), notes: Vec::new(), holds_timer: false };
        // Temporizador fino mientras se juega: solo del propio proceso, no escribe nada.
        // shortcut: si el usuario activa la retención a mano a mitad de partida, el final la suelta.
        session.holds_timer = !timer::status().held && timer::hold(true).is_ok();
        if !ctx.elevated {
            session.notes.push("Sin privilegios de administrador: solo se cambia lo de tu usuario.".into());
        }
        let (tweaks, services) = match Self::plan(ctx) {
            Ok(plan) => plan,
            Err(e) => {
                session.notes.push(format!("No se pudo preparar la sesión: {e}"));
                Default::default()
            }
        };
        self.session = Some(session);
        if tweaks.is_empty() && services.is_empty() {
            return;
        }
        // Primero se anota lo que se va a hacer; sin anotación o sin copia no se toca nada.
        let previous = self.journal.clone();
        add_missing(&mut self.journal.tweaks, &tweaks);
        add_missing(&mut self.journal.services, &services);
        let ready = self.save().and_then(|()| ctx.backup.archive().map(|_| ()).map_err(|e| e.to_string()));
        if let Err(e) = ready {
            self.journal = previous;
            let _ = self.save();
            self.note(format!("No se aplicó nada: {e}"));
            return;
        }
        for id in tweaks {
            match catalog::apply(id, ctx.backup, ctx.hw, ctx.elevated) {
                Ok(ApplyOutcome::Applied) => {}
                Ok(_) => self.journal.tweaks.retain(|t| t != id),
                Err(e) => {
                    self.journal.tweaks.retain(|t| t != id);
                    self.note(format!("{id}: {e}"));
                }
            }
        }
        for name in services {
            if let Err(e) = pause(ctx.backup, name) {
                self.journal.services.retain(|s| s != name);
                self.note(format!("{name}: {e}"));
            }
        }
        if let Err(e) = self.save() {
            self.note(format!("No se pudo guardar la sesión: {e}"));
        }
    }

    /// Actualiza los juegos de la sesión y sube la prioridad de procesos nuevos.
    fn follow(&mut self, running: &[Running], ctx: &Context) {
        let Some(session) = self.session.as_mut() else { return };
        for r in running {
            if !session.games.contains(&r.game_name) {
                session.games.push(r.game_name.clone());
            }
            // Los juegos de Riot corren bajo Vanguard: no se les toca la prioridad.
            if !ctx.settings.raise_priority || r.source == GameSource::Riot || !session.attempted.insert(r.pid) {
                continue;
            }
            let sys = ctx.backup.system();
            let raised = sys.priority(r.pid).and_then(|class| {
                if class != NORMAL_PRIORITY {
                    return Ok(false); // el juego o el usuario ya eligieron otra
                }
                sys.set_priority(r.pid, ABOVE_NORMAL_PRIORITY).map(|()| true)
            });
            match raised {
                Ok(true) => session.boosted.push(Boosted { pid: r.pid, game: r.game_name.clone() }),
                Ok(false) => {}
                Err(e) => session.notes.push(format!("{}: Windows no permite cambiar su prioridad ({e})", r.game_name)),
            }
        }
    }

    fn note(&mut self, text: String) {
        if let Some(session) = self.session.as_mut() {
            session.notes.push(text);
        }
    }

    /// Deshace la sesión (o lo que quedara de una anterior). Lo que no se pueda
    /// restaurar sigue anotado para el siguiente intento.
    pub fn end(&mut self, backup: &BackupEngine) -> EndReport {
        let mut report = EndReport::default();
        if let Some(session) = self.session.take() {
            if session.holds_timer {
                let _ = timer::hold(false);
            }
            for boost in session.boosted {
                let sys = backup.system();
                // Solo si sigue subida: el proceso pudo cerrarse o cambiarla él.
                if sys.priority(boost.pid).is_ok_and(|c| c == ABOVE_NORMAL_PRIORITY) {
                    if let Err(e) = sys.set_priority(boost.pid, NORMAL_PRIORITY) {
                        report.failed.push(format!("prioridad de {}: {e}", boost.game));
                    }
                }
            }
        }
        self.misses = 0;
        let undo = |owner: &str| match backup.restore_tweak(owner) {
            Ok(s) if s.failed.is_empty() => Ok(s.restored.len()),
            Ok(s) => Err(s.failed[0].1.clone()),
            Err(e) => Err(e.to_string()),
        };
        // Orden inverso al de aplicación.
        let mut keep = Journal::default();
        for name in std::mem::take(&mut self.journal.services).into_iter().rev() {
            match undo(&service_owner(&name)) {
                Ok(n) => report.restored += n,
                Err(e) => {
                    report.failed.push(format!("{name}: {e}"));
                    keep.services.insert(0, name);
                }
            }
        }
        for id in std::mem::take(&mut self.journal.tweaks).into_iter().rev() {
            match undo(&id) {
                Ok(n) => report.restored += n,
                Err(e) => {
                    report.failed.push(format!("{id}: {e}"));
                    keep.tweaks.insert(0, id);
                }
            }
        }
        self.journal = keep;
        if let Err(e) = self.save() {
            report.failed.push(format!("sesión: {e}"));
        }
        report
    }
}

fn add_missing(list: &mut Vec<String>, new: &[&str]) {
    for item in new {
        if !list.iter().any(|i| i == item) {
            list.push(item.to_string());
        }
    }
}

fn target(service: &str) -> Target {
    Target::Service { name: service.to_string() }
}

/// Respalda y detiene: el mismo orden que cualquier tweak.
fn pause(backup: &BackupEngine, name: &str) -> Result<(), String> {
    let snap = backup.snapshot_before_apply(&service_owner(name), &target(name)).map_err(|e| e.to_string())?;
    match backup.system().stop_service(name) {
        Ok(()) => backup.mark_applied(&snap).map_err(|e| e.to_string()),
        Err(e) => {
            backup.abort(&snap, &e.to_string()).map_err(|a| format!("{e}; al restaurar: {a}"))?;
            Err(e.to_string())
        }
    }
}

// ───────────────────────────── Tests ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::hardware::tests::{fake_cpu, fake_profile};
    use crate::core::hardware::CpuVendor;
    use crate::core::platform::fake::FakeSystem;
    use crate::core::platform::{is_protected_service, SystemApi};
    use crate::core::settings::tests::Scratch;
    use crate::core::tweaks::catalog::tests::{engine, factory};
    use std::sync::Arc;

    fn hw() -> HardwareProfile {
        fake_profile(fake_cpu(CpuVendor::Amd, false, &[(6, 2, 0, 16)]), &[0x1002], 26200)
    }

    fn settings() -> BoosterSettings {
        BoosterSettings {
            enabled: true,
            session_tweaks: true,
            raise_priority: true,
            paused_services: vec!["WSearch".into(), "SysMain".into(), "vgc".into()],
            ..BoosterSettings::default()
        }
    }

    fn game(sys: &FakeSystem, pid: u32, source: GameSource) -> Running {
        sys.mem().processes.insert(pid, ("juego.exe".into(), r"D:\J\juego.exe".into(), NORMAL_PRIORITY));
        Running { game_id: format!("g{pid}"), game_name: format!("Juego {pid}"), source, pid }
    }

    fn state(sys: &FakeSystem) -> impl PartialEq + std::fmt::Debug {
        (sys.dump_registry(), sys.mem().clone())
    }

    fn run<T>(sys: &Arc<FakeSystem>, test: impl FnOnce(&BackupEngine, &HardwareProfile) -> T) -> T {
        test(&engine(sys), &hw())
    }

    #[test]
    fn los_servicios_pausables_no_son_anticheat() {
        assert!(SERVICES.iter().all(|s| !is_protected_service(s.name)));
        assert!(SERVICES.iter().all(|s| s.anticheat_safe || s.warning.is_some()));
    }

    #[test]
    fn una_partida_cambia_cosas_y_al_cerrar_todo_vuelve() {
        let sys = factory("booster_completo");
        run(&sys, |backup, hw| {
            let running = [game(&sys, 500, GameSource::Steam)];
            let before = state(&sys);
            let cfg = settings();
            let ctx = Context { backup, hw, elevated: true, settings: &cfg };
            let mut booster = Booster::in_memory();

            let Some(Event::Started { tweaks, services, purge, .. }) = booster.tick(&running, &ctx) else { panic!() };
            assert!(tweaks > 0 && services == 2 && !purge, "{tweaks} {services}");
            assert!(!sys.service_config("WSearch").unwrap().unwrap().running);
            assert_eq!(sys.priority(500).unwrap(), ABOVE_NORMAL_PRIORITY);
            let view = booster.view().unwrap();
            assert!(view.notes.is_empty(), "{:?}", view.notes);
            // Nada que requiera reiniciar ni ninguna preferencia duradera entra en una sesión.
            for id in &view.tweaks {
                assert!(!catalog::handler(id).unwrap().needs_reboot(), "{id}");
                assert!(!NOT_PER_SESSION.contains(&id.as_str()), "{id}");
            }
            // La Optimización de distribución sí: evita subir actualizaciones mientras se juega.
            assert!(view.tweaks.iter().any(|id| *id == "network.delivery_optimization.peering"), "{:?}", view.tweaks);
            assert_eq!(booster.tick(&running, &ctx), None, "la sesión sigue abierta");

            // Un hueco corto no la cierra; dos revisiones seguidas, sí.
            assert_eq!(booster.tick(&[], &ctx), None);
            let Some(Event::Ended(report)) = booster.tick(&[], &ctx) else { panic!() };
            assert!(report.failed.is_empty(), "{report:?}");
            assert_eq!(state(&sys), before);
        });
    }

    #[test]
    fn apagar_el_booster_termina_la_sesion() {
        let sys = factory("booster_apagado");
        run(&sys, |backup, hw| {
            let running = [game(&sys, 7, GameSource::Epic)];
            let before = state(&sys);
            let mut cfg = settings();
            let mut booster = Booster::in_memory();
            booster.tick(&running, &Context { backup, hw, elevated: true, settings: &cfg });
            cfg.enabled = false;
            let ctx = Context { backup, hw, elevated: true, settings: &cfg };
            assert!(matches!(booster.tick(&running, &ctx), Some(Event::Ended(_))));
            assert_eq!(state(&sys), before);
            assert_eq!(booster.tick(&running, &ctx), None, "apagado no hace nada");
        });
    }

    #[test]
    fn lo_que_ya_estaba_aplicado_o_decide_el_usuario_se_respeta() {
        let sys = factory("booster_respeta");
        run(&sys, |backup, hw| {
            catalog::apply("system.ui.menu_delay", backup, hw, true).unwrap();
            let running = [game(&sys, 8, GameSource::Steam)];
            let cfg = settings();
            let ctx = Context { backup, hw, elevated: true, settings: &cfg };
            let mut booster = Booster::in_memory();
            booster.tick(&running, &ctx);
            let applied = booster.view().unwrap().tweaks;
            assert!(!applied.iter().any(|t| t == "system.ui.menu_delay"));

            // El usuario hace permanente uno de la sesión.
            let kept = applied[0].clone();
            booster.disown(&[&kept]);
            booster.end(backup);
            assert!(!backup.active_for_tweak("system.ui.menu_delay").unwrap().is_empty());
            assert!(!backup.active_for_tweak(&kept).unwrap().is_empty(), "{kept}");
        });
    }

    #[test]
    fn tras_un_cierre_inesperado_se_recupera_desde_el_diario() {
        let sys = factory("booster_diario");
        let dir = Scratch::new("booster_diario");
        run(&sys, |backup, hw| {
            let running = [game(&sys, 9, GameSource::Steam)];
            let cfg = BoosterSettings { raise_priority: false, ..settings() };
            let before = state(&sys);
            let mut booster = Booster::load(&dir.0);
            booster.tick(&running, &Context { backup, hw, elevated: true, settings: &cfg });
            drop(booster); // la app muere sin cerrar la sesión

            let mut next = Booster::load(&dir.0);
            assert!(next.has_leftovers());
            assert!(next.end(backup).failed.is_empty());
            assert_eq!(state(&sys), before);
            assert!(!dir.0.join(JOURNAL).exists());
        });
    }

    #[test]
    fn prioridad_denegada_o_juego_de_riot_no_se_fuerza() {
        let sys = factory("booster_protegido");
        run(&sys, |backup, hw| {
            let running = [game(&sys, 10, GameSource::Riot), game(&sys, 11, GameSource::Steam)];
            sys.mem().protected.push(11);
            let cfg = BoosterSettings { session_tweaks: false, paused_services: Vec::new(), ..settings() };
            let ctx = Context { backup, hw, elevated: true, settings: &cfg };
            let mut booster = Booster::in_memory();
            booster.tick(&running, &ctx);
            booster.tick(&running, &ctx);
            let view = booster.view().unwrap();
            assert_eq!((view.boosted, view.notes.len()), (0, 1), "{:?}", view.notes);
            assert_eq!(sys.mem().processes[&10].2, NORMAL_PRIORITY);
            assert!(backup.history(10).unwrap().is_empty());
        });
    }

    #[test]
    fn sin_elevacion_no_toca_servicios_ni_hklm() {
        let sys = factory("booster_sin_admin");
        run(&sys, |backup, hw| {
            let running = [game(&sys, 12, GameSource::Steam)];
            let cfg = settings();
            let mut booster = Booster::in_memory();
            booster.tick(&running, &Context { backup, hw, elevated: false, settings: &cfg });
            let view = booster.view().unwrap();
            assert!(view.services.is_empty());
            assert!(sys.service_config("WSearch").unwrap().unwrap().running);
            assert!(booster.end(backup).failed.is_empty());
        });
    }
}
