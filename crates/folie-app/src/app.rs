use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, RichText};
use folie_dmx::NullOutput;
use folie_dmx::artnet::ArtNet;
use folie_dmx::SerialInterface;
use folie_dmx::enttec::{self, PortCandidate};
use folie_dmx::udmx::{self, UdmxCandidate};
use folie_dmx::CHANNELS_PER_UNIVERSE;
use folie_engine::{Command, EngineConfig, EngineHandle, OutputBinding, Snapshot};
use folie_fixture::library::LoadError;
use folie_fixture::{Library, Patch};

use folie_control::Console;

use crate::cmdline::CommandLine;
use crate::fixtures::FixturesView;
use crate::pools::PoolsView;
use crate::storage::{ArtNetSettings, OscSettings, RemoteSettings, SacnSettings, SoundSettings, Storage};
use crate::theme;

mod about;
mod file;
mod help;
#[cfg(test)]
mod manual;
mod midi;
mod remote;
mod sound;
mod sounds;
mod videos;
mod welcome;
mod windows;

/// Rafraîchissement de l'interface : largement suffisant pour suivre le moteur à 44 Hz.
const UI_REFRESH: Duration = Duration::from_millis(33);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    Percent,
    Dmx,
}

impl DisplayMode {
    pub fn format(self, value: u8) -> String {
        match self {
            Self::Percent => format!("{:.0}", value as f32 / 255.0 * 100.0),
            Self::Dmx => value.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum OutputChoice {
    Virtual,
    /// Un port série, et le type d'interface qu'on y suppose.
    Port { path: String, kind: SerialInterface },
    /// Le premier uDMX branché (USB direct, pas de port série).
    Udmx,
}

impl OutputChoice {
    /// Nom court, pour la pastille.
    fn short_name(&self) -> &'static str {
        match self {
            Self::Virtual => "Virtuelle",
            Self::Port { kind, .. } => kind.short_name(),
            Self::Udmx => "uDMX",
        }
    }

    /// Jamais essayée sur une vraie interface ?
    fn untested(&self) -> bool {
        match self {
            Self::Virtual => false,
            Self::Port { kind, .. } => !kind.tested_on_hardware(),
            Self::Udmx => true,
        }
    }

    /// Description complète, pour les bulles d'aide.
    fn describe(&self, usb_universe: usize) -> String {
        let untested = if self.untested() { format!(" ({})", folie_dmx::interface::UNTESTED) } else { String::new() };
        match self {
            Self::Virtual => "Sortie virtuelle : aucune interface DMX".to_string(),
            Self::Port { path, kind } => format!("{} sur {path}, univers {}{untested}", kind.long_name(), usb_universe + 1),
            Self::Udmx => format!("uDMX (Anyma), univers {}{untested}", usb_universe + 1),
        }
    }
}

/// Ce qu'on a demandé dans le menu des interfaces.
#[derive(Debug, Clone, PartialEq, Eq)]
enum InterfaceAction {
    Choose(OutputChoice),
    Refresh,
}

/// Menu des interfaces : la sortie virtuelle, chaque port série avec le type d'interface à y
/// supposer, les uDMX détectés. Les interfaces jamais essayées sont marquées.
fn interface_menu(ui: &mut egui::Ui, ports: &[PortCandidate], udmx: &[UdmxCandidate], current: &OutputChoice) -> Option<InterfaceAction> {
    let mut action = None;
    theme::section(ui, "Sortie DMX");
    if ui.selectable_label(*current == OutputChoice::Virtual, "Virtuelle (aucune interface)").clicked() {
        action = Some(InterfaceAction::Choose(OutputChoice::Virtual));
    }
    for port in ports {
        let chosen = matches!(current, OutputChoice::Port { path, .. } if *path == port.path);
        let mut text = if port.is_ftdi { format!("{}  [FTDI]", port.path) } else { port.path.clone() };
        if chosen {
            text = format!("● {text}");
        }
        ui.menu_button(text, |ui| {
            ui.label(RichText::new("Type d'interface sur ce port").size(11.0).color(theme::MUTED));
            for kind in SerialInterface::ALL {
                let choice = OutputChoice::Port { path: port.path.clone(), kind };
                let label = if kind.tested_on_hardware() {
                    kind.long_name().to_string()
                } else {
                    format!("{} — {}", kind.long_name(), folie_dmx::interface::UNTESTED)
                };
                if ui.selectable_label(*current == choice, label).clicked() {
                    action = Some(InterfaceAction::Choose(choice));
                }
            }
        });
    }
    for device in udmx {
        let serial = device.serial_number.as_deref().map(|s| format!(", n° {s}")).unwrap_or_default();
        let label = format!("uDMX (Anyma{serial}) — {}", folie_dmx::interface::UNTESTED);
        if ui.selectable_label(*current == OutputChoice::Udmx, label).clicked() {
            action = Some(InterfaceAction::Choose(OutputChoice::Udmx));
        }
    }
    ui.separator();
    if ui.button("Rechercher les interfaces").clicked() {
        action = Some(InterfaceAction::Refresh);
    }
    action
}

/// Univers utilisés par le patch, l'univers 1 toujours compris (canaux forcés à la main).
pub(crate) fn used_universes(patch: &Patch) -> BTreeSet<usize> {
    std::iter::once(0).chain(patch.fixtures().iter().map(|f| f.universe)).collect()
}

/// Sortie choisie au lancement : la première interface FTDI détectée, avec le type choisi
/// pour ce port la dernière fois (une Enttec USB Pro sinon), puis un uDMX, sinon la sortie virtuelle.
fn startup_output(ports: &[PortCandidate], kinds: &BTreeMap<String, SerialInterface>, udmx: &[UdmxCandidate]) -> OutputChoice {
    match ports.iter().find(|p| p.is_ftdi) {
        Some(p) => OutputChoice::Port {
            path: p.path.clone(),
            kind: kinds.get(&p.path).copied().unwrap_or(SerialInterface::UsbPro),
        },
        None if !udmx.is_empty() => OutputChoice::Udmx,
        None => OutputChoice::Virtual,
    }
}

/// Mesure la fréquence réelle du moteur à partir du compteur de trames.
struct RateMeter {
    since: Instant,
    frame: u64,
    hz: f64,
}

impl RateMeter {
    fn update(&mut self, frame: u64) {
        let elapsed = self.since.elapsed().as_secs_f64();
        if elapsed >= 0.5 {
            self.hz = frame.saturating_sub(self.frame) as f64 / elapsed;
            self.since = Instant::now();
            self.frame = frame;
        }
    }
}

/// Fiches de l'utilisateur (importées, modifiées), à côté de ses réglages.
fn user_library_dir(storage: &Storage) -> Option<PathBuf> {
    storage.dir().map(|dir| dir.join("library"))
}

/// Bibliothèque livrée, complétée et corrigée par celle de l'utilisateur.
fn load_library(storage: &Storage) -> (Library, Vec<LoadError>) {
    let (library, errors) = Library::load(&library_dir(), user_library_dir(storage).as_deref());
    for err in &errors {
        log::error!("{} : {}", err.path.display(), err.message);
    }
    (library, errors)
}

/// Dossier de la bibliothèque : `FOLIE_LIBRARY`, sinon celui de la version distribuée
/// (`library/` à côté de l'exécutable sous Windows, `Contents/Resources/library` dans l'app
/// macOS, `share/folie-dmx/library` à côté de `bin/` sous Linux : AppImage et paquet .deb),
/// sinon `library/` du dépôt.
fn library_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("FOLIE_LIBRARY") {
        return PathBuf::from(dir);
    }
    let beside_exe = std::env::current_exe().ok().and_then(|exe| exe.parent().map(PathBuf::from));
    beside_exe
        .into_iter()
        .flat_map(|dir| [dir.join("library"), dir.join("../Resources/library"), dir.join("../share/folie-dmx/library")])
        .find(|dir| dir.is_dir())
        .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../library")))
}

/// Pour chaque canal de l'univers 1 : « Fixture N (nom) — paramètre », s'il est patché.
fn channel_labels(patch: &Patch) -> Vec<Option<String>> {
    universe_labels(patch, 0)
}

/// Nom de chaque canal d'un univers (base 0) : fixture et paramètre.
pub(crate) fn universe_labels(patch: &Patch, universe: usize) -> Vec<Option<String>> {
    let mut labels = vec![None; CHANNELS_PER_UNIVERSE];
    for f in patch.fixtures().iter().filter(|f| f.universe == universe) {
        for parameter in &f.mode().parameters {
            for (level, offset) in parameter.offsets.iter().enumerate() {
                let suffix = if level == 0 { "" } else { " (fin)" };
                if let Some(slot) = labels.get_mut(f.address as usize - 1 + *offset as usize) {
                    let number = match parameter.head {
                        Some(head) => format!("{}.{}", f.id, head + 1),
                        None => f.id.to_string(),
                    };
                    *slot = Some(format!("Fixture {number} ({}) — {}{suffix}", f.name, parameter.name));
                }
            }
        }
    }
    labels
}

pub struct FolieApp {
    /// Show, sélection et programmer : tout passe par la console.
    library: Library,
    library_errors: Vec<LoadError>,
    fixture_editor: crate::fixture_editor::FixtureEditor,
    console: Console,
    pools: PoolsView,
    /// Touche Store armée : le prochain clic sur un pool, un executor ou une cue enregistre.
    store_armed: bool,
    /// Executors dont la touche Flash est maintenue.
    flash_held: std::collections::BTreeSet<u32>,
    command_line: CommandLine,
    channel_labels: Vec<Option<String>>,
    file: file::FileState,
    windows: windows::WindowsState,
    fixtures_view: FixturesView,
    fixture_sheet: crate::fixture_sheet::FixtureSheet,
    snapshot: Snapshot,
    ports: Vec<PortCandidate>,
    /// uDMX branchés.
    udmx: Vec<UdmxCandidate>,
    /// Type d'interface choisi pour chaque port série.
    serial_kinds: BTreeMap<String, SerialInterface>,
    output: OutputChoice,
    /// Univers de Folie (base 0) envoyé par l'interface USB, qui n'en sort qu'un.
    pub(crate) usb_universe: usize,
    /// Sortie Art-Net, envoyée en plus de `output`.
    pub(crate) artnet: ArtNetSettings,
    /// Univers envoyés en Art-Net au dernier branchement des sorties.
    artnet_universes: BTreeSet<usize>,
    /// Réponse aux ArtPoll, tant que l'Art-Net est actif : les consoles voient Folie.
    pub(crate) artnet_poll: Option<folie_dmx::artnet::PollResponder>,
    /// Sortie sACN, envoyée en plus de `output`.
    pub(crate) sacn: SacnSettings,
    pub(crate) remote_settings: RemoteSettings,
    /// Serveur de la télécommande web, quand elle est active.
    pub(crate) remote: Option<folie_remote::RemoteServer>,
    pub(crate) osc_settings: OscSettings,
    /// Serveur OSC, quand il est actif.
    pub(crate) osc: Option<folie_remote::osc::OscServer>,
    pub(crate) midi_settings: folie_remote::midi::MidiSettings,
    /// MIDI ouvert, quand il est actif.
    pub(crate) midi: Option<folie_remote::midi::MidiServer>,
    pub(crate) midi_view: midi::MidiView,
    /// Lecture des sons du show.
    pub(crate) playback: crate::playback_sound::SoundPlayback,
    pub(crate) sounds_view: sounds::SoundsView,
    /// Clips et sortie plein écran sur le vidéoprojecteur.
    pub(crate) video: crate::video_output::VideoOutput,
    /// Adresses de cet ordinateur, montrées pour la télécommande et l'OSC.
    addresses: crate::network::AddressCache,
    /// Fenêtre « À propos » ouverte.
    about_open: bool,
    /// Aide des commandes.
    pub(crate) help: help::HelpView,
    pub(crate) sound_settings: SoundSettings,
    /// Entrée audio en marche, et les réactions qu'elle applique.
    pub(crate) audio: Option<folie_audio::input::AudioInput>,
    audio_setup: folie_show::sound::SoundSetup,
    audio_devices: Vec<folie_audio::input::InputDevice>,
    /// Dernier total d'erreurs de sortie, et quand il a augmenté.
    output_errors: (u64, Option<Instant>),
    error: Option<String>,
    display: DisplayMode,
    fader_page: usize,
    /// Univers montré par la grille et les faders de la fenêtre Sortie DMX (base 0).
    monitor_universe: usize,
    /// Canaux choisis dans la grille de Sortie DMX (univers affiché).
    grid_selection: crate::monitor::GridSelection,
    /// La grille montre ce qui part en mode invité plutôt que ce que Folie calcule.
    monitor_guest: bool,
    selected: Option<u16>,
    rate: RateMeter,
    /// Grand Master : valeur enregistrée dans les réglages, dernière valeur vue et depuis quand.
    grand_master: GrandMasterMemory,
}

/// Le Grand Master se règle de partout (barre du haut, ligne de commande, OSC, MIDI,
/// télécommande) : on l'enregistre une fois qu'il ne bouge plus depuis une seconde.
struct GrandMasterMemory {
    saved: f32,
    seen: f32,
    since: Instant,
}

impl FolieApp {
    pub fn new(cc: &eframe::CreationContext<'_>, storage: Storage) -> Self {
        // Identité visuelle : sombre (régie), polices et couleurs de Folie-DMX.
        crate::theme::apply(&cc.egui_ctx);
        let engine = folie_engine::spawn(
            EngineConfig::default(),
            vec![OutputBinding { universe: 0, output: Box::new(NullOutput), guest: false }],
        );
        let (library, library_errors) = load_library(&storage);
        let console = Console::new(engine);
        let workspace = storage.workspace();
        let layouts = storage.layouts();
        let artnet = storage.artnet();
        let sacn = storage.sacn();
        let usb_universe = storage.usb_universe().min(folie_engine::MAX_UNIVERSES - 1);
        let serial_kinds = storage.serial_interfaces();
        let remote_settings = storage.remote();
        let osc_settings = storage.osc();
        let midi_settings = storage.midi();
        let sound_output = storage.sound_output();
        let video_display = storage.video_display();
        let sound_preview_output = storage.sound_preview_output();
        let sound_preview_pair = storage.sound_preview_pair();
        let sound_settings = storage.sound();
        let grand_master = storage.grand_master();
        if grand_master < 1.0 {
            console.set_grand_master(grand_master);
        }
        let mut app = Self {
            snapshot: console.engine().snapshot(),
            console,
            pools: PoolsView::new(),
            store_armed: false,
            flash_held: Default::default(),
            command_line: CommandLine::new(),
            library,
            library_errors,
            fixture_editor: Default::default(),
            channel_labels: vec![None; CHANNELS_PER_UNIVERSE],
            file: file::FileState::new(storage),
            windows: windows::WindowsState::new(workspace, layouts),
            fixtures_view: FixturesView::new(),
            fixture_sheet: Default::default(),
            ports: Vec::new(),
            udmx: Vec::new(),
            serial_kinds,
            output: OutputChoice::Virtual,
            usb_universe,
            artnet,
            artnet_universes: BTreeSet::from([0]),
            artnet_poll: None,
            sacn,
            remote_settings,
            remote: None,
            osc_settings,
            osc: None,
            midi_settings,
            midi: None,
            midi_view: Default::default(),
            // Les tests ne touchent pas à la carte son.
            playback: {
                let mut playback = if cfg!(test) {
                    crate::playback_sound::SoundPlayback::silent()
                } else {
                    crate::playback_sound::SoundPlayback::new(sound_output)
                };
                playback.preview.device = sound_preview_output;
                playback.preview.pair = sound_preview_pair;
                playback
            },
            sounds_view: Default::default(),
            video: crate::video_output::VideoOutput::new(video_display),
            addresses: Default::default(),
            about_open: false,
            help: Default::default(),
            sound_settings,
            audio: None,
            audio_setup: Default::default(),
            audio_devices: Vec::new(),
            output_errors: (0, None),
            error: None,
            display: DisplayMode::Percent,
            fader_page: 0,
            monitor_universe: 0,
            grid_selection: Default::default(),
            monitor_guest: false,
            selected: None,
            rate: RateMeter { since: Instant::now(), frame: 0, hz: 0.0 },
            grand_master: GrandMasterMemory { saved: grand_master, seen: grand_master, since: Instant::now() },
        };
        app.refresh_ports();
        // Les tests ne doivent jamais ouvrir l'interface réelle branchée sur la machine.
        let choice = if cfg!(test) { OutputChoice::Virtual } else { startup_output(&app.ports, &app.serial_kinds, &app.udmx) };
        if choice != OutputChoice::Virtual || app.artnet.enabled || app.sacn.enabled {
            app.apply_outputs(choice);
        }
        if app.remote_settings.enabled {
            app.remote_changed(&cc.egui_ctx);
        }
        if app.midi_settings.enabled {
            app.midi_changed();
        }
        if app.osc_settings.enabled {
            app.osc_changed(&cc.egui_ctx);
        }
        if app.sound_settings.enabled {
            app.sound_changed();
        }
        #[cfg(all(target_os = "macos", not(test)))]
        file::route_quit_to_main_window(cc);
        #[cfg(all(target_os = "macos", not(test)))]
        file::dark_title_bars();
        app.startup();
        app
    }

    fn refresh_ports(&mut self) {
        match enttec::find_ports() {
            Ok(ports) => self.ports = ports,
            Err(err) => self.error = Some(format!("Recherche des ports : {err}")),
        }
        // Les tests ne dépendent pas des appareils USB branchés sur la machine.
        if !cfg!(test) {
            self.udmx = udmx::find();
        }
    }

    fn engine(&self) -> &EngineHandle {
        self.console.engine()
    }

    pub(crate) fn user_library_dir(&self) -> Option<PathBuf> {
        user_library_dir(&self.file.storage)
    }

    /// Relit les bibliothèques, après un import. Les fixtures déjà patchées gardent
    /// leur fiche : elle est dans le show.
    pub(crate) fn reload_library(&mut self) {
        (self.library, self.library_errors) = load_library(&self.file.storage);
    }

    fn patch_changed(&mut self) {
        self.console.patch_changed();
        self.channel_labels = channel_labels(&self.console.show.patch);
    }

    /// Enregistre le Grand Master dans les réglages quand il s'est posé.
    fn remember_grand_master(&mut self) {
        let level = self.snapshot.grand_master;
        let memory = &mut self.grand_master;
        if level != memory.seen {
            (memory.seen, memory.since) = (level, Instant::now());
        } else if level != memory.saved && memory.since.elapsed() >= Duration::from_secs(1) {
            memory.saved = level;
            self.file.storage.set_grand_master(level);
        }
    }

    /// Fin d'un geste (clic relâché, touche) : ce qu'il a changé devient annulable par
    /// Oops, en une seule étape même pour un long glissé.
    pub(crate) fn gesture_checkpoint(&mut self, ctx: &egui::Context) {
        let ended = ctx.input(|i| {
            i.raw.events.iter().any(|e| {
                matches!(e, egui::Event::PointerButton { pressed: false, .. } | egui::Event::Key { pressed: true, .. })
            })
        });
        if ended {
            self.console.checkpoint(None);
        }
        // Un Oops a remis un ancien patch : libellés des canaux à refaire.
        if self.console.take_oops_restored() {
            self.patch_changed();
        }
    }

    fn toggle_blackout(&mut self) {
        self.engine().send(Command::Blackout(!self.snapshot.blackout));
    }

    fn select_output(&mut self, choice: OutputChoice) {
        self.apply_outputs(choice);
    }

    /// Sorties du moteur : la sortie choisie, plus l'Art-Net s'il est actif. Une adresse
    /// Art-Net illisible désactive l'Art-Net et le dit, sans toucher à l'autre sortie.
    fn apply_outputs(&mut self, choice: OutputChoice) {
        let primary: Box<dyn folie_dmx::DmxOutput> = match &choice {
            OutputChoice::Virtual => Box::new(NullOutput),
            OutputChoice::Port { path, kind } => match kind.open(path) {
                Ok(output) => output,
                Err(err) => {
                    self.error = Some(format!("Ouverture de {path} ({}) : {err}", kind.short_name()));
                    return;
                }
            },
            OutputChoice::Udmx => match udmx::open() {
                Ok(output) => output,
                Err(err) => {
                    self.error = Some(format!("Ouverture du uDMX : {err}"));
                    return;
                }
            },
        };
        if let OutputChoice::Port { path, kind } = &choice
            && self.serial_kinds.get(path) != Some(kind)
        {
            self.serial_kinds.insert(path.clone(), *kind);
            self.file.storage.set_serial_interfaces(&self.serial_kinds);
        }
        let mut outputs = vec![OutputBinding { universe: self.usb_universe, output: primary, guest: false }];
        self.error = None;
        self.artnet_universes = used_universes(&self.console.show.patch);
        if self.artnet.enabled {
            match self.open_artnet() {
                Ok(bindings) => outputs.extend(bindings),
                Err(err) => {
                    self.artnet.enabled = false;
                    self.error = Some(err);
                }
            }
        }
        self.update_poll_responder();
        if self.sacn.enabled {
            let destination = self.sacn.destination.trim();
            let target = if destination.is_empty() {
                Ok(None)
            } else {
                destination.parse::<std::net::IpAddr>().map(Some).map_err(|_| format!("sACN : adresse « {destination} » illisible"))
            };
            let opened = target.and_then(|ip| {
                folie_dmx::sacn::Sacn::open(self.sacn.universe, ip, self.sacn.priority).map_err(|err| format!("sACN : {err}"))
            });
            match opened {
                Ok(sacn) => outputs.push(OutputBinding { universe: 0, output: Box::new(sacn), guest: false }),
                Err(err) => {
                    self.sacn.enabled = false;
                    self.error = Some(err);
                }
            }
        }
        self.engine().send(Command::SetOutputs(outputs));
        self.output = choice;
        self.file.storage.set_artnet(&self.artnet);
        self.file.storage.set_sacn(&self.sacn);
        self.file.storage.set_usb_universe(self.usb_universe);
    }

    /// Une sortie Art-Net par univers utilisé, vers sa destination (ou la destination commune).
    /// Une adresse illisible n'ouvre rien du tout.
    fn open_artnet(&self) -> Result<Vec<OutputBinding>, String> {
        let mut bindings = Vec::new();
        for &universe in &self.artnet_universes {
            let route = self.artnet.route(universe);
            if !route.enabled {
                continue;
            }
            let destination = if route.destination.trim().is_empty() { &self.artnet.destination } else { &route.destination };
            let ip = destination.trim().parse::<std::net::IpAddr>().map_err(|_| {
                format!("Art-Net : adresse « {destination} » illisible (univers {})", universe + 1)
            })?;
            let output = ArtNet::open(ip, route.port_address).map_err(|err| format!("Art-Net : {err}"))?;
            bindings.push(OutputBinding { universe, output: Box::new(output), guest: route.guest });
        }
        Ok(bindings)
    }

    /// Répond aux ArtPoll tant que l'Art-Net est actif, en annonçant les univers envoyés.
    /// Le port 6454 peut être pris : l'Art-Net part quand même, seule l'annonce manque.
    fn update_poll_responder(&mut self) {
        if !self.artnet.enabled {
            self.artnet_poll = None;
            return;
        }
        let info = folie_dmx::artnet::PollInfo {
            short_name: "Folie-DMX".into(),
            long_name: format!("Folie-DMX {}", env!("CARGO_PKG_VERSION")),
            port_addresses: self
                .artnet_universes
                .iter()
                .map(|u| self.artnet.route(*u))
                .filter(|r| r.enabled)
                .map(|r| r.port_address)
                .collect(),
        };
        match &self.artnet_poll {
            Some(responder) => responder.set_info(info),
            // Les tests n'écoutent pas le vrai port Art-Net de la machine.
            None if cfg!(test) => {}
            None => match folie_dmx::artnet::PollResponder::start(info) {
                Ok(responder) => self.artnet_poll = Some(responder),
                Err(err) => log::warn!("Art-Net : pas de réponse aux ArtPoll (port 6454) : {err}"),
            },
        }
    }

    /// Le patch utilise-t-il d'autres univers qu'au dernier branchement des sorties ?
    /// Alors l'Art-Net est rebranché, pour que chaque univers parte.
    fn follow_patch_universes(&mut self) {
        if self.artnet.enabled && used_universes(&self.console.show.patch) != self.artnet_universes {
            self.artnet_changed();
        }
    }

    /// Les réglages Art-Net ou sACN ont changé : on reconstruit les sorties.
    pub(crate) fn artnet_changed(&mut self) {
        let choice = self.output.clone();
        self.apply_outputs(choice);
    }

    /// Barre du haut en trois zones : le show et les menus à gauche, les touches de jeu au
    /// centre, les états (sortie, Art-Net, télécommande) et l'affichage à droite.
    fn top_bar(&mut self, ui: &mut egui::Ui) {
        const HEIGHT: f32 = 32.0;
        const GAP: f32 = 12.0;
        let row = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(ui.available_width(), HEIGHT));
        let zone = |rect: egui::Rect, layout: egui::Layout| egui::UiBuilder::new().max_rect(rect).layout(layout);
        let centered = egui::Align::Center;
        let left = ui
            .scope_builder(zone(row, egui::Layout::left_to_right(centered)), |ui| {
                let logo = crate::brand::mark_widget(ui, 24.0).interact(egui::Sense::click());
                if logo.on_hover_text("À propos de Folie-DMX").clicked() {
                    self.about_open = true;
                }
                self.file_status(ui);
                ui.add_space(4.0);
                self.file_menu(ui);
                self.windows_menu(ui);
            })
            .response
            .rect;
        let right = ui
            .scope_builder(zone(row, egui::Layout::right_to_left(centered)), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                self.display_switch(ui);
                self.remote_button(ui);
                // L'Art-Net part en plus de la sortie choisie ; il se règle dans la fenêtre Sortie DMX.
                if self.artnet.enabled {
                    let count = self.artnet_universes.iter().filter(|u| self.artnet.route(**u).enabled).count();
                    let plural = if count > 1 { "s" } else { "" };
                    let help = format!("Art-Net vers {}, {count} univers envoyé{plural} : réglages dans la fenêtre Sortie DMX", self.artnet.destination);
                    if theme::status_chip(ui, crate::icons::NETWORK, "Art-Net", Some(theme::GO)).on_hover_text(help).clicked() {
                        self.windows.open(crate::workspace::WindowKind::Output);
                    }
                }
                if self.sacn.enabled {
                    let to = if self.sacn.destination.trim().is_empty() { "multicast".to_string() } else { self.sacn.destination.clone() };
                    let help = format!("sACN univers {} ({to}) : réglages dans la fenêtre Sortie DMX", self.sacn.universe);
                    if theme::status_chip(ui, crate::icons::NETWORK, "sACN", Some(theme::GO)).on_hover_text(help).clicked() {
                        self.windows.open(crate::workspace::WindowKind::Output);
                    }
                }
                self.output_chip(ui);
                self.forced_chip(ui);
            })
            .response
            .rect;
        // Les touches de jeu au centre de la fenêtre si elles y tiennent, sinon au milieu de
        // la place libre, sinon sur une seconde ligne : jamais par-dessus menus et états.
        let width_id = egui::Id::unique("play_keys_width");
        let width = ui.data(|d| d.get_temp::<f32>(width_id)).unwrap_or(4.0 * 92.0);
        let (free_left, free_right) = (left.max.x + GAP, right.min.x - GAP);
        let at = |x: f32, y: f32| egui::Rect::from_center_size(egui::pos2(x, y), egui::vec2(width, HEIGHT));
        let keys = match at(row.center().x, row.center().y) {
            k if k.min.x >= free_left && k.max.x <= free_right => k,
            _ if free_right - free_left >= width => at((free_left + free_right) / 2.0, row.center().y),
            _ => at(row.center().x, row.max.y + 4.0 + HEIGHT / 2.0),
        };
        let used = ui.scope_builder(zone(keys, egui::Layout::left_to_right(centered)), |ui| self.play_keys(ui)).response.rect;
        ui.data_mut(|d| d.insert_temp(width_id, used.width()));
    }

    /// STORE, CLEAR, BLIND et BLACKOUT : les touches qu'on joue, au centre.
    fn play_keys(&mut self, ui: &mut egui::Ui) {
        // Serré : la barre doit tenir sur une ligne dès 1440 points (MacBook Air 13 pouces).
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.spacing_mut().button_padding.x = 6.0;
        ui.spacing_mut().icon_spacing = 4.0;
        crate::pools::store_key(ui, &mut self.store_armed);
        let clear_help = "Vide le programmer : fixtures à leurs valeurs par défaut, canaux forcés relâchés";
        if ui.add(theme::key_button("CLEAR", theme::LINE, theme::SURFACE_2, theme::TEXT)).on_hover_text(clear_help).clicked() {
            let result = self.console.execute("ClearAll");
            self.command_line.report(result);
        }
        let blind = self.console.blind();
        let button = if blind {
            theme::key_button("BLIND", theme::INFO, theme::INFO, Color32::WHITE)
        } else {
            theme::key_button("BLIND", theme::INFO, theme::INFO.gamma_multiply(0.14), Color32::from_rgb(140, 185, 245))
        };
        let help = if blind {
            "Blind actif : le programmer ne sort pas. Cliquer pour revenir au programmer live (commande Blind)"
        } else {
            "Programmer à part, qui ne sort pas : préparer sans toucher à la scène (commande Blind)"
        };
        if ui.add(button).on_hover_text(help).clicked() {
            let result = self.console.execute("Blind");
            self.command_line.report(result);
        }
        let highlight = self.console.highlight();
        let button = if highlight {
            theme::key_button("HIGHLIGHT", theme::SELECTION, theme::SELECTION, Color32::from_rgb(40, 32, 6))
        } else {
            theme::key_button("HIGHLIGHT", theme::SELECTION, theme::SELECTION.gamma_multiply(0.12), theme::SELECTION)
        };
        let help = if highlight {
            "Highlight allumé : la sélection à fond, en blanc, rien n'est enregistré. Cliquer pour l'éteindre (H)"
        } else {
            "La sélection à fond, ouverte et en blanc, par-dessus tout, sans rien enregistrer (H ; flèches : fixture suivante ou précédente)"
        };
        if ui.add(button).on_hover_text(help).clicked() {
            let outcome = self.console.set_highlight(!highlight);
            self.command_line.report(Ok(outcome));
        }
        let blackout = self.snapshot.blackout;
        let button = if blackout {
            theme::key_button("BLACKOUT", theme::DANGER, theme::DANGER, Color32::WHITE)
        } else {
            theme::key_button("BLACKOUT", theme::DANGER, theme::DANGER.gamma_multiply(0.18), Color32::from_rgb(255, 138, 132))
        };
        let help = if blackout { "Sortie coupée : cliquer pour rallumer (B)" } else { "Coupe toute la sortie (B)" };
        if ui.add(button).on_hover_text(help).clicked() {
            self.toggle_blackout();
        }
        self.grand_master_fader(ui);
        // GO principal, sur l'executor sélectionné (Espace).
        ui.separator();
        if let Some(result) = crate::playback_ui::main_go(ui, &mut self.console, false) {
            self.command_line.report(result);
        }
    }

    /// Grand Master : « GM » et une réglette, verte à 100 %, ambre en dessous.
    /// Double-clic : retour à 100 %.
    fn grand_master_fader(&mut self, ui: &mut egui::Ui) {
        let level = self.snapshot.grand_master;
        let color = if level < 1.0 { theme::EXECUTOR } else { theme::GO };
        let label = ui.label(RichText::new("GM").family(theme::medium()).color(color));
        let mut percent = (level * 100.0).round();
        let response = ui
            .scope(|ui| {
                ui.visuals_mut().selection.bg_fill = color.gamma_multiply(0.8);
                ui.spacing_mut().slider_width = 70.0;
                ui.add(egui::Slider::new(&mut percent, 0.0..=100.0).show_value(false).trailing_fill(true))
            })
            .inner
            .labelled_by(label.id)
            .on_hover_text(format!("Grand Master : toutes les intensités de la sortie (commande GrandMaster At 80). Double-clic ou {}-clic : 100 %", theme::ALT));
        ui.label(RichText::new(format!("{percent:.0} %")).monospace().size(12.0).color(color));
        // Le curseur d'egui ne capte que le glissé : le double-clic se lit sur le pointeur.
        let (alt, double) = ui.input(|i| (i.modifiers.alt, i.pointer.button_double_clicked(egui::PointerButton::Primary)));
        let reset = (double && response.hovered()) || (alt && (response.changed() || response.dragged()));
        let wanted = if reset { 100.0 } else { percent };
        if wanted != (level * 100.0).round() {
            self.console.set_grand_master(wanted / 100.0);
            // Affiché tout de suite, sans attendre la trame suivante du moteur.
            self.snapshot.grand_master = wanted / 100.0;
        }
    }

    /// Canaux forcés à la main (faders de Sortie DMX, commande `Dmx`) : on ne les oublie pas.
    fn forced_chip(&mut self, ui: &mut egui::Ui) {
        let forced: usize = self.snapshot.channel_overrides.iter().map(|u| u.iter().flatten().count()).sum();
        if forced == 0 {
            return;
        }
        let label = if forced > 1 { format!("{forced} canaux forcés") } else { "1 canal forcé".to_string() };
        let help = "Canaux DMX forcés par-dessus tout (Sortie DMX, commande Dmx) ; clic : les rendre tous";
        if theme::status_chip(ui, crate::icons::DMX, &label, Some(theme::DANGER)).on_hover_text(help).clicked() {
            self.console.engine().send(folie_engine::Command::ReleaseAllChannels);
        }
    }

    /// Sortie choisie, en pastille : un clic ouvre la liste des interfaces.
    fn output_chip(&mut self, ui: &mut egui::Ui) {
        let unplugged = !self.snapshot.output_offline.is_empty();
        let short = self.output.short_name();
        let (label, help) = if unplugged && self.output != OutputChoice::Virtual {
            (format!("{short} débranchée"), format!("{} : reconnexion automatique dès son retour", self.output.describe(self.usb_universe)))
        } else {
            (short.to_string(), self.output.describe(self.usb_universe))
        };
        let state = match &self.output {
            _ if unplugged => Some(theme::DANGER),
            OutputChoice::Virtual => None,
            _ => Some(theme::GO),
        };
        let response = theme::status_chip(ui, crate::icons::DMX, &label, state).on_hover_text(format!("{help} ; clic : choisir la sortie"));
        let mut action = None;
        egui::Popup::menu(&response).show(|ui| {
            action = interface_menu(ui, &self.ports, &self.udmx, &self.output);
        });
        self.interface_action(action);
    }

    /// Applique un choix du menu des interfaces.
    fn interface_action(&mut self, action: Option<InterfaceAction>) {
        match action {
            Some(InterfaceAction::Refresh) => self.refresh_ports(),
            Some(InterfaceAction::Choose(choice)) if choice != self.output => self.select_output(choice),
            _ => {}
        }
    }

    /// Valeurs en % ou en DMX.
    fn display_switch(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            // Dans une disposition de droite à gauche : DMX d'abord.
            ui.selectable_value(&mut self.display, DisplayMode::Dmx, RichText::new("DMX").monospace().size(12.0))
                .on_hover_text("Valeurs en DMX (0 à 255)");
            ui.selectable_value(&mut self.display, DisplayMode::Percent, RichText::new("%").monospace().size(12.0))
                .on_hover_text("Valeurs en pourcentage");
        });
    }

    /// Barre d'état : un message d'erreur s'il y en a un, l'essentiel à droite.
    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for name in &self.snapshot.output_offline {
                let text = format!("{name} débranchée : reconnexion automatique dès qu'elle revient");
                ui.label(RichText::new(text).size(12.0).color(theme::DANGER));
            }
            if let Some(err) = &self.error {
                ui.label(RichText::new(err).size(12.0).color(theme::DANGER));
            }
            if !self.library_errors.is_empty() {
                let details: Vec<String> =
                    self.library_errors.iter().map(|e| format!("{} : {}", e.path.display(), e.message)).collect();
                let text = format!("{} fichier(s) de bibliothèque ignoré(s)", self.library_errors.len());
                ui.label(RichText::new(text).size(12.0).color(theme::DANGER)).on_hover_text(details.join("\n"));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                let snap = &self.snapshot;
                let small = |text: String, color| RichText::new(text).monospace().size(11.0).color(color);
                let output = if !snap.output_offline.is_empty() {
                    small("sortie débranchée".into(), theme::DANGER)
                } else if self.output_errors.1.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
                    small(format!("{} erreur(s) de sortie", snap.output_errors), theme::DANGER)
                } else {
                    small("sortie OK".into(), theme::GO)
                };
                let help = format!("Sortie : {} ; {} erreur(s) depuis le lancement", snap.output_names.join(", "), snap.output_errors);
                ui.label(output).on_hover_text(help);
                if snap.late_frames > 0 {
                    ui.label(small(format!("{} trame(s) en retard", snap.late_frames), theme::EXECUTOR))
                        .on_hover_text("Trames émises après leur échéance : l'ordinateur est très chargé");
                }
                ui.label(small(format!("{:.0} Hz", self.rate.hz), theme::MUTED)).on_hover_text(format!("Trame {}", snap.frame));
                let fixtures = self.console.show.patch.fixtures().len();
                let plural = if fixtures > 1 { "s" } else { "" };
                ui.label(small(format!("{fixtures} fixture{plural} patchée{plural}"), theme::MUTED));
            });
        });
    }
}

impl eframe::App for FolieApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let was_offline = std::mem::take(&mut self.snapshot.output_offline);
        self.snapshot = self.engine().snapshot();
        if self.snapshot.output_errors > self.output_errors.0 {
            self.output_errors = (self.snapshot.output_errors, Some(Instant::now()));
        }
        // Une interface revenue : on le dit sur la ligne de commande.
        for name in was_offline.iter().filter(|n| !self.snapshot.output_offline.contains(n)) {
            self.command_line.feedback = Some((true, format!("{name} reconnectée")));
        }
        self.rate.update(self.snapshot.frame);
        self.remember_grand_master();
        // La sélection change aussi à la souris : le highlight la suit.
        self.console.sync_highlight();
        self.follow_patch_universes();
        // Les macros en cours avancent à chaque image (leurs « Wait » comptent ici).
        for result in self.console.tick_macros(Instant::now()) {
            if self.command_line.report(result) {
                self.mark_dirty();
            }
        }
        // Commandes des cues qui viennent de partir (OSC vers Reaper…).
        for result in self.console.tick_cue_commands(&self.snapshot) {
            if self.command_line.report(result) {
                self.mark_dirty();
            }
        }

        let ctx = ui.ctx().clone();
        self.remote_tick();
        self.sound_playback_tick(&ctx);
        self.video_playback_tick();
        self.sound_tick();
        self.global_shortcuts(&ctx);
        if ctx.input(|i| i.viewport().close_requested()) {
            self.save_workspace_if_changed(true);
        }
        self.file_tick(&ctx);

        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(4.0);
            self.top_bar(ui);
            ui.add_space(4.0);
        });
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        let mut command_changed = false;
        egui::Panel::bottom("command").show(ui, |ui| {
            ui.add_space(4.0);
            command_changed = self.command_line.show(ui, &mut self.console);
            if std::mem::take(&mut self.command_line.help_requested) {
                self.help.open = true;
            }
            ui.add_space(4.0);
        });
        if command_changed {
            self.mark_dirty();
        }
        let programmer = egui::CentralPanel::default().show(ui, |ui| {
            if self.console.selection().is_empty() {
                self.welcome(ui);
                None
            } else {
                self.fixtures_view.attribute_panel(ui, &mut self.console, &self.snapshot, self.display)
            }
        });
        if let Some(result) = programmer.inner
            && self.command_line.report(result)
        {
            self.mark_dirty();
        }
        self.show_windows(&ctx);
        self.show_video_output(&ctx);
        self.gesture_checkpoint(&ctx);

        self.file_modals(&ctx);
        self.layout_dialog(&ctx);
        self.about_dialog(&ctx);
        self.help_window(&ctx);
        ctx.request_repaint_after(UI_REFRESH);
    }

    fn on_exit(&mut self) {
        self.file_exit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui::accesskit::Role;
    use crate::workspace::{Placement, WindowKind, WindowState, Workspace};
    use folie_fixture::{FeatureGroup, FixtureId, Target};
    use egui_kittest::kittest::{By, Queryable};

    /// Fenêtres simulées à droite du Programmer, pour ne pas masquer ses réglages.
    fn test_workspace() -> Workspace {
        let window = |kind, x: f32, y: f32, w: f32, h: f32| WindowState {
            kind,
            placement: Placement::at_size(egui::pos2(x, y), egui::vec2(w, h)),
            preset_family: None,
        };
        Workspace {
            main: Placement::default(),
            windows: vec![
                window(WindowKind::Patch, 1000.0, 40.0, 500.0, 560.0),
                window(WindowKind::Fixtures, 1000.0, 650.0, 500.0, 500.0),
                window(WindowKind::Groups, 1520.0, 40.0, 340.0, 360.0),
                window(WindowKind::Presets, 1520.0, 430.0, 340.0, 420.0),
            ],
            closed: Default::default(),
        }
    }

    #[test]
    fn startup_picks_the_first_ftdi_interface() {
        let port = |path: &str, is_ftdi| PortCandidate { path: path.into(), is_ftdi, description: None, serial_number: None };
        let none = BTreeMap::new();
        assert_eq!(startup_output(&[], &none, &[]), OutputChoice::Virtual);
        assert_eq!(startup_output(&[port("/dev/cu.Bluetooth", false)], &none, &[]), OutputChoice::Virtual, "pas une interface DMX");
        let ports = [port("/dev/cu.Bluetooth", false), port("/dev/cu.usbserial-EN1", true)];
        assert_eq!(
            startup_output(&ports, &none, &[]),
            OutputChoice::Port { path: "/dev/cu.usbserial-EN1".into(), kind: SerialInterface::UsbPro }
        );
        let kinds = BTreeMap::from([("/dev/cu.usbserial-EN1".to_string(), SerialInterface::OpenDmx)]);
        assert_eq!(
            startup_output(&ports, &kinds, &[]),
            OutputChoice::Port { path: "/dev/cu.usbserial-EN1".into(), kind: SerialInterface::OpenDmx },
            "le type choisi la dernière fois pour ce port"
        );
        let udmx = [UdmxCandidate { bus: 1, address: 4, serial_number: None }];
        assert_eq!(startup_output(&ports[..1], &none, &udmx), OutputChoice::Udmx);
    }

    fn harness(storage: Storage) -> Harness<'static, FolieApp> {
        harness_with(storage, test_workspace(), egui::vec2(1960.0, 1200.0))
    }

    fn harness_with(storage: Storage, workspace: Workspace, size: egui::Vec2) -> Harness<'static, FolieApp> {
        let mut harness = Harness::builder().with_size(size).build_eframe(move |cc| {
            let mut app = FolieApp::new(cc, storage);
            app.windows = windows::WindowsState::new(Some(workspace), Default::default());
            app
        });
        harness.run_steps(2);
        harness
    }

    /// Traite les clics en attente, laisse au moteur le temps d'exécuter les
    /// commandes envoyées, puis rafraîchit l'interface avec son nouvel état.
    fn settle(harness: &mut Harness<'_, FolieApp>) {
        harness.run_steps(2);
        std::thread::sleep(Duration::from_millis(60));
        harness.run_steps(2);
    }

    #[test]
    fn patch_four_mh6_and_program_them() {
        let mut harness = harness(Storage::disabled());

        // Type : la bibliothèque est triée, la MH 2 vient en premier.
        choose_type(&mut harness, "Martin Rush MH 6 Wash");
        harness.state_mut().fixtures_view.form.quantity = 4;
        harness.run_steps(2);
        harness.get_by_label("Patcher").click();
        settle(&mut harness);

        let app = harness.state();
        let addresses: Vec<u16> = app.console.show.patch.fixtures().iter().map(|f| f.address).collect();
        assert_eq!(addresses, [1, 15, 29, 43]);
        assert_eq!(app.console.selection().len(), 4);
        assert_eq!(app.snapshot.patch.fixtures().len(), 4, "le moteur a reçu le patch");

        // Valeurs par défaut : shutter ouvert (12), pan/tilt au centre, zoom 128.
        let out = &app.snapshot.output[0];
        assert_eq!(out.get(1), Ok(12));
        assert_eq!(out.get(10), Ok(128));
        assert_eq!(out.get(9), Ok(128));
        harness.get_by_label("Supprimer (4)"); // la touche dit combien de fixtures elle retirerait
        harness.get_by_label("56 / 512 canaux · 4 fixtures");

        // Carte de l'univers : un clic sélectionne la fixture, Cmd-clic en ajoute une.
        harness.get_by_label("2 · Rush MH 6 Wash 2 : 1.015–028").click();
        harness.run_steps(2);
        assert_eq!(harness.state().console.selection(), [Target::whole(FixtureId(2))]);
        harness.get_by_label("3 · Rush MH 6 Wash 3 : 1.029–042").click_modifiers(egui::Modifiers::COMMAND);
        harness.run_steps(2);
        assert_eq!(harness.state().console.selection().len(), 2);
        harness.get_by_label("Supprimer (2)");
        harness.get_by_label("Tout sélectionner").click();
        harness.run_steps(2);

        harness.get_by_label("Full").click();
        settle(&mut harness);
        // Option-clic sur la barre du Dimmer : relâché sur les 4, le shutter reste ouvert.
        harness.get_by_role_and_label(Role::Slider, "Dimmer").click_modifiers(egui::Modifiers::ALT);
        settle(&mut harness);
        assert_eq!(harness.state().snapshot.output[0].get(2), Ok(0), "dimmer relâché");
        assert_eq!(harness.state().snapshot.output[0].get(1), Ok(8), "shutter toujours ouvert");
        harness.get_by_label("Full").click();
        settle(&mut harness);
        harness.get_by_role_and_label(Role::ComboBox, "Color Wheel").click();
        harness.run_steps(2);
        harness.get_by_label("Color 5 (R255 G245 B0 W0)").click(); // entièrement visible dans la liste
        settle(&mut harness);

        let out = &harness.state().snapshot.output[0];
        for base in [0, 14, 28, 42] {
            assert_eq!(out.get(base + 2), Ok(255), "dimmer fixture à {}", base + 1);
            assert_eq!(out.get(base + 3), Ok(255), "dimmer fin");
            assert_eq!(out.get(base + 8), Ok(31), "couleur 5 sur la roue simulée (DMX 31 à 35)");
        }

        // FOLIE_UI_CAPTURE=<dossier> enregistre une image de l'écran pour vérifier la mise en page.
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("fixtures.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        // Les cadres se replient d'un clic sur leur titre, et se déplient de même.
        harness.get_by_role_and_label(Role::DisclosureTriangle, "POSITION").click();
        harness.run_steps(2);
        assert!(harness.query_by_role_and_label(Role::Slider, "Pan").is_none(), "Position repliée");
        harness.get_by_role_and_label(Role::Slider, "Zoom"); // les autres cadres restent ouverts
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("fixtures-collapsed.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_role_and_label(Role::DisclosureTriangle, "POSITION").click();
        harness.run_steps(2);
        harness.get_by_role_and_label(Role::Slider, "Pan");

        // R : Retirer, le programmer lâche la sélection ; Maj-R : Release, pour Store.
        assert!(!harness.state().console.programmer().is_empty());
        harness.key_press(egui::Key::R);
        harness.run_steps(2);
        assert!(harness.state().console.programmer().is_empty(), "R relâche la sélection");
        harness.get_by_label("4 cible(s) retirée(s) du programmer");
        harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::R);
        harness.run_steps(2);
        assert!(!harness.state().console.released().is_empty(), "Maj-R marque la sélection relâchée");
        // Dans la ligne de commande (qui garde la main après Entrée), R reste une lettre.
        command(&mut harness, "Fixture 1 At 50");
        harness.key_press(egui::Key::R);
        harness.run_steps(2);
        assert!(!harness.state().console.programmer().is_empty(), "R tapé dans la commande ne relâche rien");
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);

        harness.get_by_label("CLEAR").click();
        settle(&mut harness);
        let out = &harness.state().snapshot.output[0];
        assert_eq!((out.get(2), out.get(8)), (Ok(0), Ok(0)));
    }

    #[test]
    fn sunstrip_sub_fixtures() {
        let mut harness = harness(Storage::disabled());

        choose_type(&mut harness, "Showtec Sunstrip Active MKII");
        harness.run_steps(2);
        harness.get_by_role_and_label(Role::ComboBox, "Mode").click();
        harness.run_steps(2);
        harness.get_by_label("Individual (10 canaux)").click();
        let form = &mut harness.state_mut().fixtures_view.form;
        form.quantity = 2;
        form.first_id = 10;
        harness.run_steps(2);
        harness.get_by_label("Patcher").click();
        settle(&mut harness);
        let addresses: Vec<u16> = harness.state().console.show.patch.fixtures().iter().map(|f| f.address).collect();
        assert_eq!(addresses, [1, 11]);

        // Ouvre la fixture 10 et ne sélectionne que sa cellule 3.
        harness.get_all_by_label("Afficher les sous-fixtures").next().unwrap().click();
        harness.run_steps(2);
        harness.get_by_label("10.3").click();
        settle(&mut harness);
        harness.get_by_label("Full").click();
        settle(&mut harness);
        let out = &harness.state().snapshot.output[0];
        let lamps: Vec<u8> = (1..=10).map(|ch| out.get(ch).unwrap()).collect();
        assert_eq!(lamps, [0, 0, 255, 0, 0, 0, 0, 0, 0, 0]);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("sunstrip.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        // La fixture 11 entière : ses 10 lampes d'un coup.
        harness.get_all_by_label("11").next().unwrap().click(); // la ligne du patch, avant les cases de pool
        settle(&mut harness);
        harness.get_by_label("Full").click();
        settle(&mut harness);
        let out = &harness.state().snapshot.output[0];
        assert!((11..=20).all(|ch| out.get(ch) == Ok(255)));
        assert_eq!(out.get(1), Ok(0));
    }


    /// Une ligne de la fenêtre Fixtures, par son numéro (« 2 », « 10.3 »).
    fn sheet_row<'h>(harness: &'h Harness<'_, FolieApp>, number: &'h str) -> egui_kittest::Node<'h> {
        harness.get(By::new().role(Role::Row).label(number))
    }

    fn selection(harness: &Harness<'_, FolieApp>) -> Vec<String> {
        harness.state().console.selection().iter().map(|t| t.to_string()).collect()
    }

    /// Patche des Sunstrip en mode Individual (10 cellules) à partir du numéro donné.
    fn patch_sunstrips(harness: &mut Harness<'_, FolieApp>, quantity: u32, first_id: u32) {
        choose_type(harness, "Showtec Sunstrip Active MKII");
        harness.run_steps(2);
        harness.get_by_role_and_label(Role::ComboBox, "Mode").click();
        harness.run_steps(2);
        harness.get_by_label("Individual (10 canaux)").click();
        let form = &mut harness.state_mut().fixtures_view.form;
        form.quantity = quantity;
        form.first_id = first_id;
        harness.run_steps(2);
        harness.get_by_label("Patcher").click();
        settle(harness);
    }

    #[test]
    fn fixture_sheet_shows_live_values_and_selects() {
        use crate::fixture_sheet::{animated, live_row};
        use crate::theme::Source;
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Fixtures,
            placement: Placement::at_size(egui::pos2(1000.0, 620.0), egui::vec2(900.0, 560.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(1960.0, 1200.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 4);
        patch_sunstrips(&mut harness, 1, 10);
        command(&mut harness, "ClearAll");

        // 1 : tenue par l'executor ; 2 : dans le programmer ; 3 : un cercle ; 4 : strobe.
        command(&mut harness, "Fixture 1 At 100");
        command(&mut harness, "Store Cue 1 Fade 0");
        command(&mut harness, "ClearAll");
        command(&mut harness, "Go Executor 1");
        command(&mut harness, "Fixture 2 At 50");
        command(&mut harness, "Fixture 3");
        command(&mut harness, "Effect 4");
        command(&mut harness, "Fixture 4");
        {
            let console = &mut harness.state_mut().console;
            let fixture = console.show.patch.get(FixtureId(4)).unwrap().clone();
            let shutter = fixture.mode().parameters.iter().find(|p| p.attribute == folie_fixture::Attribute::Shutter).unwrap().clone();
            let strobe = shutter
                .capabilities
                .iter()
                .find(|c| matches!(&c.kind, folie_fixture::CapabilityKind::Shutter { effect, .. } if effect == "Strobe"))
                .expect("plage de strobe")
                .select_value();
            console.set_like(&shutter, strobe);
        }
        command(&mut harness, "Fixture 10.3 At 100");
        settle(&mut harness);

        let app = harness.state();
        let effects = animated(&app.console, &app.snapshot);
        let row = |target| live_row(&app.console, &app.snapshot, target, &effects, DisplayMode::Percent);
        let one = row(Target::whole(FixtureId(1)));
        let intensity = one.intensity.clone().unwrap();
        assert_eq!((intensity.value, intensity.source), (1.0, Source::Executor));
        assert_eq!(one.color.as_ref().map(|c| (c.value, c.source)), Some(([255, 255, 255], Source::Default)), "blanc par défaut");
        assert_eq!(one.pan.as_ref().map(|p| (p.value.as_str(), p.source)), Some(("0°", Source::Default)));
        assert!(one.zoom.is_some() && one.strobe.is_none() && one.effects.is_empty());
        let two = row(Target::whole(FixtureId(2))).intensity.unwrap();
        assert!((two.value - 0.5).abs() < 0.01 && two.source == Source::Programmer, "{two:?}");
        let three = row(Target::whole(FixtureId(3)));
        assert_eq!((three.pan.unwrap().source, three.tilt.unwrap().source), (Source::Effect, Source::Effect));
        assert_eq!(three.effects.len(), 1, "le nom du cercle");
        assert_eq!(row(Target::whole(FixtureId(4))).strobe, Some(Source::Programmer));
        // Sunstrip : la fixture entière montre sa lampe la plus haute, la cellule la sienne, sans couleur.
        let strip = row(Target::whole(FixtureId(10)));
        assert_eq!(strip.intensity.map(|i| (i.value, i.source)), Some((1.0, Source::Programmer)));
        assert!(strip.color.is_none() && strip.pan.is_none());
        let cell = |head| row(Target { fixture: FixtureId(10), head: Some(head) }).intensity.unwrap().value;
        assert_eq!((cell(2), cell(3)), (1.0, 0.0));

        // Sélection : clic, Maj-clic (plage), Cmd-clic (retire).
        harness.get_by_label("Aucune").click();
        harness.run_steps(2);
        sheet_row(&harness, "2").click();
        harness.run_steps(2);
        assert_eq!(selection(&harness), ["2"]);
        sheet_row(&harness, "4").click_modifiers(egui::Modifiers::SHIFT);
        harness.run_steps(2);
        assert_eq!(selection(&harness), ["2", "3", "4"]);
        sheet_row(&harness, "3").click_modifiers(egui::Modifiers::COMMAND);
        harness.run_steps(2);
        assert_eq!(selection(&harness), ["2", "4"]);

        // Glisser de la 3 vers la 1 : sélection dans le sens du geste.
        let (from, to) = (sheet_row(&harness, "3").rect().center(), sheet_row(&harness, "1").rect().center());
        harness.hover_at(from);
        harness.run_steps(1);
        harness.drag_at(from);
        harness.run_steps(1);
        for step in 1..=4 {
            harness.hover_at(from + (to - from) * step as f32 / 4.0);
            harness.run_steps(1);
        }
        assert_eq!(selection(&harness), ["3", "2", "1"]);
        harness.drop_at(to);
        harness.run_steps(2);
        assert_eq!(selection(&harness), ["3", "2", "1"], "le relâcher garde la sélection");

        // Sous-fixtures dépliées, puis une seule cellule sélectionnée.
        harness.get_by_label("Afficher les sous-fixtures").click();
        harness.run_steps(2);
        sheet_row(&harness, "10.3").click();
        harness.run_steps(2);
        assert_eq!(selection(&harness), ["10.3"]);
        harness.get(By::new().role(Role::Row).label("10.10"));
        sheet_row(&harness, "1").click_modifiers(egui::Modifiers::COMMAND);
        sheet_row(&harness, "2").click_modifiers(egui::Modifiers::COMMAND);
        harness.run_steps(2);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let image = harness.render().expect("rendu");
            let window = image::imageops::crop_imm(&image, 990, 600, 920, 600).to_image();
            window.save(std::path::Path::new(&dir).join("fixture-sheet.png")).expect("écriture de l'image");
        }

        // Filtres : par type, puis par groupe.
        let shown = |h: &Harness<'_, FolieApp>| {
            ["1", "2", "3", "4", "10"].into_iter().filter(|n| h.query(By::new().role(Role::Row).label(n)).is_some()).collect::<Vec<_>>()
        };
        harness.get(By::new().role(Role::Button).label("Showtec Sunstrip Active MKII")).click();
        harness.run_steps(2);
        assert_eq!(shown(&harness), ["10"]);
        harness.get_by_label("Tous").click();
        harness.run_steps(2);
        harness.get_by_label("Aucune").click();
        harness.run_steps(2);
        command(&mut harness, "Fixture 3 + 1");
        command(&mut harness, r#"Store Group 1 "Cour""#);
        harness.get_by_role_and_label(Role::ComboBox, "Groupe").click();
        harness.run_steps(2);
        harness.get_by_label("1 Cour").click();
        harness.run_steps(2);
        assert_eq!(shown(&harness), ["1", "3"]);
        harness.get_by_label("Tout sélectionner").click();
        harness.run_steps(2);
        assert_eq!(selection(&harness), ["1", "3"], "seulement les fixtures affichées");

        // Cmd-F ferme la fenêtre, puis la rouvre.
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
        harness.run_steps(2);
        assert!(!harness.state().windows.workspace.is_open(WindowKind::Fixtures));
        assert!(harness.query(By::new().role(Role::Row).label("1")).is_none());
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
        harness.run_steps(2);
        sheet_row(&harness, "1");
    }

    #[test]
    fn blind_key_shows_the_blind_programmer_without_output() {
        use crate::fixture_sheet::{animated, live_row};
        use crate::theme::Source;
        const BANNER: &str =
            "Programmer blind : rien de ce que vous réglez ne sort, Store l'enregistre. La scène garde le programmer live.";
        let mut harness = harness(Storage::disabled());
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 1 At 100");
        assert!(harness.query_by_label(BANNER).is_none());

        harness.get(By::new().role(Role::Button).label("BLIND")).click(); // la touche, pas le bandeau
        settle(&mut harness);
        assert!(harness.state().console.blind());
        assert_eq!(harness.get_all_by_label(BANNER).count(), 2, "au-dessus du Programmer et dans la fenêtre Fixtures");
        command(&mut harness, "Fixture 2 At 50");
        assert_eq!((output(&harness, 2), output(&harness, 16)), (255, 0), "rien ne sort du blind");
        // La feuille montre le programmer blind là où il a des valeurs, la sortie ailleurs.
        let app = harness.state();
        let effects = animated(&app.console, &app.snapshot);
        let intensity =
            |id| live_row(&app.console, &app.snapshot, Target::whole(FixtureId(id)), &effects, DisplayMode::Percent).intensity.unwrap();
        let two = intensity(2);
        assert!((two.value - 0.5).abs() < 0.01 && two.source == Source::Programmer, "{two:?}");
        assert_eq!(intensity(1).value, 1.0, "le live, toujours sur scène");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("blind.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        harness.get(By::new().role(Role::Button).label("BLIND")).click(); // la touche, pas le bandeau
        settle(&mut harness);
        assert!(!harness.state().console.blind());
        assert!(harness.query_by_label(BANNER).is_none());
        harness.get_by_label("Blind coupé : retour au programmer live (1 élément repris)");
        assert_eq!((output(&harness, 2), output(&harness, 16)), (255, 0));
    }

    /// Remplace le texte du champ « Adresse » du menu ouvert, puis valide par Entrée.
    fn type_address(harness: &mut Harness<'_, FolieApp>, text: &str) {
        harness.get_by_role_and_label(Role::TextInput, "Adresse").focus();
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.get_by_role_and_label(Role::TextInput, "Adresse").type_text(text);
        harness.run_steps(1);
        harness.key_press(egui::Key::Enter);
        settle(harness);
    }

    /// Le Patch en grand, et la fenêtre Fixtures dessous, sans les pools.
    fn patch_harness() -> Harness<'static, FolieApp> {
        let window = |kind, y: f32, h: f32| WindowState {
            kind,
            placement: Placement::at_size(egui::pos2(1000.0, y), egui::vec2(700.0, h)),
            preset_family: None,
        };
        let workspace = Workspace {
            main: Placement::default(),
            windows: vec![window(WindowKind::Patch, 40.0, 580.0), window(WindowKind::Fixtures, 680.0, 480.0)],
            closed: Default::default(),
        };
        harness_with(Storage::disabled(), workspace, egui::vec2(1960.0, 1200.0))
    }

    #[test]
    fn mounting_from_the_patch_window() {
        let mut harness = patch_harness();
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        harness.get_by_label("Aucune").click();
        harness.run_steps(2);
        command(&mut harness, r#"Fixture 1 Thru 2 Attribute "Pan" At 25"#);
        harness.state_mut().file.dirty = false;

        harness.get_by_label("Montage…").click();
        harness.run_steps(2);
        harness.get_by_label("Montage de 2 asservis");
        harness.get_by_label("Pan inversé").click();
        settle(&mut harness);
        let patch = &harness.state().console.show.patch;
        for id in [1, 2] {
            assert!(patch.orientation(FixtureId(id)).invert_pan, "fixture {id}");
            assert!(!patch.orientation(FixtureId(id)).invert_tilt);
        }
        // Pan de la MH 6 sur le canal 10 : 25 % devient 75 % à la sortie.
        assert_eq!((output(&harness, 10), output(&harness, 24)), (191, 191));
        assert!(harness.state().file.dirty, "le show est à enregistrer");
    }

    #[test]
    fn pause_beside_the_main_go_and_park_marks() {
        let mut harness = patch_harness();
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        harness.get_by_label("Aucune").click();
        harness.run_steps(2);
        command(&mut harness, "Fixture 1 At 0");
        command(&mut harness, "Store Cue 1");
        command(&mut harness, "Fixture 1 At 100");
        command(&mut harness, "Store Cue 2 Fade 2");
        command(&mut harness, "ClearAll");
        command(&mut harness, "Go");
        command(&mut harness, "Go");
        std::thread::sleep(std::time::Duration::from_millis(400));
        // Échap rend le clavier à la console : P tapé dans la commande resterait une lettre.
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);
        harness.key_press(egui::Key::P);
        settle(&mut harness);
        assert!(harness.state().snapshot.executors[&1].paused, "en pause, à la touche P");
        let frozen = output(&harness, 2);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(output(&harness, 2), frozen, "le fondu est figé");

        // Park : la fixture 2 garde sa valeur, marquée dans le patch.
        command(&mut harness, "Fixture 2 At 60");
        harness.key_press(egui::Key::Escape);
        harness.get_by_label("Park").click();
        settle(&mut harness);
        assert!(harness.state().file.dirty, "le park est enregistré dans le show");
        harness.get_by_label("Unpark");
        command(&mut harness, "Fixture 2 At 0");
        settle(&mut harness);
        assert_eq!(output(&harness, 16), 153, "parquée à 60 %");
        harness.get_by_label("2 · Rush MH 6 Wash 2 · 1.015–028 · park");
        // La fenêtre Programmer relit la valeur parquée, même sur une copie du paramètre.
        let state = harness.state();
        let fixture = state.console.show.patch.get(FixtureId(2)).unwrap();
        let dimmer = fixture.mode().parameters[1].clone();
        let shown = crate::fixtures::shown_value(&state.console, &state.snapshot, fixture, 1, &dimmer);
        assert_eq!(shown.map(|v| v >> 8), Some(153));
        let key = folie_fixture::ParamKey { fixture: FixtureId(2), parameter: 1 };
        assert_eq!(crate::fixtures::source_of(&state.console, &state.snapshot, key, false), theme::Source::Parked);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("pause-park.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        harness.get_by_label("Pause").click();
        settle(&mut harness);
        assert!(!harness.state().snapshot.executors[&1].paused, "relancé");
    }

    /// La touche Prog Time du Programmer, et les temps propres affichés à côté des valeurs.
    #[test]
    fn prog_time_key_and_programmer_times() {
        let mut harness = patch_harness();
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 3);
        harness.get_by_label("Aucune").click();
        harness.run_steps(2);
        command(&mut harness, "Fixture 1 Thru 3 At 100 Delay 0 Thru 1");
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);
        harness.get_by_label("délai 0–1 s");
        harness.get_by_label("Prog Time").click();
        settle(&mut harness);
        assert!(harness.state().console.prog_time().on, "allumé à la touche");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("prog-time.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        // Clear en Prog Time : la sortie redescend en fondu (2 s par défaut).
        command(&mut harness, "ClearAll");
        settle(&mut harness);
        let fading = output(&harness, 2);
        assert!(fading > 0 && fading < 255, "en plein fondu : {fading}");
        harness.get_by_label("Prog Time").click();
        settle(&mut harness);
        assert!(!harness.state().console.prog_time().on, "éteint, même sans sélection");
    }

    /// La frise des temps : les formes étalent les délais, Essayer rejoue la sélection.
    #[test]
    fn timing_frise_spreads_and_replays() {
        let mut harness = patch_harness();
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 3);
        harness.get_by_label("Aucune").click();
        harness.run_steps(2);
        command(&mut harness, "Fixture 1 Thru 3 At 100");
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);
        assert!(harness.query_by_label("Depuis le centre").is_none(), "la frise est repliée au départ");
        harness.get_by_label("TEMPS").click();
        harness.run_steps(2);
        let delays = |h: &Harness<'_, FolieApp>| {
            let console = &h.state().console;
            [1, 2, 3].map(|f| console.times_of(folie_fixture::Target::whole(FixtureId(f)), Some(folie_fixture::FeatureGroup::Dimmer)).delay)
        };
        harness.get_by_label("Depuis le centre").click();
        harness.run_steps(2);
        assert_eq!(delays(&harness), [Some(1.0), Some(0.0), Some(1.0)]);
        harness.get_by_label("Vers le centre").click();
        harness.run_steps(2);
        assert_eq!(delays(&harness), [Some(0.0), Some(1.0), Some(0.0)]);
        assert_eq!(harness.state().console.spreading().shape, folie_control::spreading::Shape::ToCenter, "la frise règle le Fan commun");
        // Wings tapé en ligne de commande : la frise le montre et l'applique.
        command(&mut harness, "Wings 2");
        harness.key_press(egui::Key::Escape);
        harness.get_by_label("Aucune");
        harness.get_by_label("Linéaire").click();
        harness.run_steps(2);
        assert_eq!(delays(&harness), [Some(0.0), Some(1.0), Some(0.0)], "2 ailes sur 3 : 0 → 1, puis la troisième seule");
        command(&mut harness, "Wings Off");
        harness.key_press(egui::Key::Escape);
        harness.get_by_label("Linéaire").click();
        harness.run_steps(2);
        assert_eq!(delays(&harness), [Some(0.0), Some(0.5), Some(1.0)]);
        harness.get_by_label("fondu 1 s · délai 0–1 s");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("frise-temps.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("Essayer").click();
        settle(&mut harness);
        let (first, last) = (output(&harness, 2), output(&harness, 30));
        assert!(first > 0 && first < 255, "la première repart en fondu : {first}");
        assert_eq!(last, 0, "la dernière attend son délai");
        std::thread::sleep(std::time::Duration::from_millis(3200));
        settle(&mut harness);
        assert_eq!((output(&harness, 2), output(&harness, 30)), (255, 255), "revenues à leur valeur");
    }

    #[test]
    fn readdress_from_the_patch_table() {
        let mut harness = patch_harness();
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 4);
        harness.get_by_label("Aucune").click();
        harness.run_steps(2);
        command(&mut harness, "Fixture 2 At 50");
        harness.state_mut().file.dirty = false;

        // Clic droit sur la ligne de la fixture 2 : son adresse actuelle est dans le champ.
        harness.get_by_label("2 · Rush MH 6 Wash 2 · 1.015–028").click_secondary();
        harness.run_steps(2);
        assert_eq!(harness.get_by_role_and_label(Role::TextInput, "Adresse").value().as_deref(), Some("1.015"));
        harness.get_by_label("Fixture 2");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("patch-address-menu.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        // Conflit : expliqué dans le menu, qui reste ouvert, et rien ne bouge.
        type_address(&mut harness, "1.020");
        harness.get_by_label("Impossible : chevauche la fixture 3");
        assert_eq!(harness.state().console.show.patch.get(FixtureId(2)).unwrap().address, 15);
        type_address(&mut harness, "99.001");
        harness.get_by_label("Univers 99 : de 1 à 64");

        // Adresse libre : la fixture garde son numéro et ses valeurs, qui sortent à la nouvelle adresse.
        type_address(&mut harness, "201");
        assert_eq!(harness.state().console.show.patch.get(FixtureId(2)).unwrap().address, 201);
        assert!(harness.query_by_role_and_label(Role::TextInput, "Adresse").is_none(), "menu refermé");
        harness.get_by_label("Fixture 2 déplacée en 1.201");
        harness.get_by_label("2 · Rush MH 6 Wash 2 · 1.201–214"); // le tableau suit
        assert_eq!((output(&harness, 202), output(&harness, 16)), (128, 0));
        assert!(harness.state().file.dirty);

        // Plusieurs fixtures sélectionnées : à la suite, dans l'ordre de sélection.
        command(&mut harness, "Fixture 4 + 3");
        harness.get_by_label("3 · Rush MH 6 Wash 3 · 1.029–042").click_secondary();
        harness.run_steps(2);
        harness.get_by_label("2 fixtures sélectionnées, à la suite");
        type_address(&mut harness, "301");
        let address = |h: &Harness<'_, FolieApp>, id| h.state().console.show.patch.get(FixtureId(id)).unwrap().address;
        assert_eq!((address(&harness, 4), address(&harness, 3), address(&harness, 1)), (301, 315, 1));
        harness.get_by_label("2 fixtures déplacées à la suite à partir de 1.301");

        // La touche « Changer l'adresse… » fait de même pour la sélection.
        harness.get_by_label("Aucune").click();
        harness.run_steps(2);
        command(&mut harness, "Fixture 1");
        harness.get_by_label("Changer l'adresse…").click();
        harness.run_steps(2);
        harness.get_by_label("Fixture 1");
        type_address(&mut harness, "401");
        assert_eq!(address(&harness, 1), 401);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let image = harness.render().expect("rendu");
            let window = image::imageops::crop_imm(&image, 990, 20, 720, 620).to_image();
            window.save(std::path::Path::new(&dir).join("patch-table.png")).expect("écriture de l'image");
        }

        // Supprimer : la sélection quitte le patch.
        harness.get_by_label("Supprimer (1)").click();
        settle(&mut harness);
        assert!(harness.state().console.show.patch.get(FixtureId(1)).is_none());
        assert!(harness.query_by_label("1 · Rush MH 6 Wash 1 · 1.401–414").is_none());

        // Univers 2 : la fixture y sort, avec ses valeurs, et le patch montre sa carte.
        command(&mut harness, "Fixture 2");
        harness.get_by_label("Changer l'adresse…").click();
        harness.run_steps(2);
        type_address(&mut harness, "2.001");
        harness.get_by_label("Fixture 2 déplacée en 2.001");
        harness.get_by_label("2 · Rush MH 6 Wash 2 · 2.001–014");
        harness.get_by_label("2 · Rush MH 6 Wash 2 : 2.001–014"); // carte de l'univers 2
        let snapshot = &harness.state().snapshot;
        assert_eq!(snapshot.output.len(), 2, "le moteur a ajouté l'univers 2");
        assert_eq!((snapshot.output[1].get(2), snapshot.output[0].get(202)), (Ok(128), Ok(0)));
    }

    #[test]
    fn add_form_warns_about_conflicts_before_patching() {
        let mut harness = patch_harness();
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        // Adresse choisie à la main, sur la fixture 1 : le conflit est dit, Patcher est grisé.
        let form = &mut harness.state_mut().fixtures_view.form;
        form.auto_address = false;
        form.address = 10;
        harness.run_steps(2);
        harness.get_by_label("Conflit : Fixture 3 : chevauche la fixture 1");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let image = harness.render().expect("rendu");
            let window = image::imageops::crop_imm(&image, 990, 20, 720, 320).to_image();
            window.save(std::path::Path::new(&dir).join("patch-conflict.png")).expect("écriture de l'image");
        }
        harness.get_by_label("Patcher").click();
        settle(&mut harness);
        assert_eq!(harness.state().console.show.patch.fixtures().len(), 2, "rien n'est patché");
        // Numéro déjà pris.
        let form = &mut harness.state_mut().fixtures_view.form;
        form.address = 100;
        form.first_id = 2;
        harness.run_steps(2);
        harness.get_by_label("Conflit : Fixture 2 : la fixture 2 existe déjà");
        // Place libre : on peut patcher.
        harness.state_mut().fixtures_view.form.first_id = 3;
        harness.run_steps(2);
        harness.get_by_label("2 × 14 = 28 canaux");
        harness.get_by_label("Patcher").click();
        settle(&mut harness);
        assert_eq!(harness.state().console.show.patch.get(FixtureId(3)).unwrap().address, 100);
        harness.get_by_label("2 fixtures patchées");
    }

    /// Patche `quantity` fixtures du type donné par le formulaire, mode par défaut.
    /// Choisit un type dans la liste du Patch : on cherche son nom, puis on clique dessus.
    fn choose_type(harness: &mut Harness<'_, FolieApp>, label: &str) {
        harness.get_by_role_and_label(Role::ComboBox, "Type").click();
        harness.run_steps(2);
        harness.get_by_role_and_label(Role::TextInput, "Chercher").type_text(label);
        harness.run_steps(2);
        harness.get_by_label(label).click();
        harness.run_steps(1);
    }

    fn patch_with_form(harness: &mut Harness<'_, FolieApp>, fixture_type: &str, quantity: u32) {
        choose_type(harness, fixture_type);
        harness.state_mut().fixtures_view.form.quantity = quantity;
        harness.run_steps(2);
        harness.get_by_label("Patcher").click();
        settle(harness);
    }

    /// Fenêtre étroite : les touches de jeu ne recouvrent ni les menus ni les états.
    /// Sur un écran de 1440 points (MacBook Air 13 pouces), les touches de jeu restent sur
    /// la ligne des menus : la barre du haut ne prend pas deux lignes.
    #[test]
    fn top_bar_fits_on_one_line_on_a_laptop() {
        let mut workspace = test_workspace();
        workspace.windows.clear();
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(1440.0, 900.0));
        harness.run_steps(3);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            harness.render().expect("rendu").save(std::path::Path::new(&dir).join("top-bar.png")).unwrap();
        }
        let rect = |label: &str| harness.get_all_by_label(label).next().unwrap().rect();
        let (store, go, menus) = (rect("STORE"), rect("GO"), rect("Fenêtres"));
        assert!(store.center().y - menus.center().y < 4.0, "STORE sur la ligne des menus : {store:?} / {menus:?}");
        assert!(go.center().y - menus.center().y < 4.0, "GO aussi : {go:?}");
    }

    #[test]
    fn top_bar_keys_never_overlap_in_a_narrow_window() {
        for width in [1960.0, 1000.0, 760.0] {
            let mut harness = harness_with(Storage::disabled(), Workspace::default(), egui::vec2(width, 700.0));
            harness.run_steps(3);
            let rect = |label: &str| harness.get_by_label(label).rect();
            let keys = ["STORE", "CLEAR", "BLIND", "BLACKOUT", "GO", "Exec 1"].map(rect);
            for other in ["Fichier", "Fenêtres", "Télécommande", "Virtuelle"] {
                let other = rect(other);
                for key in keys {
                    assert!(!key.intersects(other), "largeur {width} : {key:?} recouvre {other:?}");
                }
            }
            if width == 760.0
                && let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE")
            {
                harness.render().expect("rendu").save(std::path::Path::new(&dir).join("top-bar-narrow.png")).unwrap();
            }
        }
    }

    /// Une fiche OFL téléchargée : constructeur à donner, fiche livrée de même nom à
    /// remplacer explicitement, puis la fiche est rangée, rechargée et proposée au patch.
    #[test]
    fn import_an_ofl_fixture_into_the_user_library() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("donnees");
        let downloads = dir.path().join("Téléchargements");
        std::fs::create_dir_all(&downloads).unwrap();
        let builtin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../library/robe/robin-ledbeam-350.json");
        let json = std::fs::read_to_string(builtin).unwrap().replacen("Robin LEDBeam 350", "Robin LEDBeam 350 corrigée", 1);
        let file = downloads.join("robin-ledbeam-350.json");
        std::fs::write(&file, json).unwrap();

        let mut harness = harness(Storage::at(&data));
        {
            let app = harness.state_mut();
            let library = app.library.clone();
            app.fixtures_view.begin_import(&file, &library);
        }
        harness.run_steps(2);
        harness.get_by_label("Importer une fiche");
        harness.get_by_label("Robin LEDBeam 350 corrigée");
        // Dossier Téléchargements : le constructeur n'est pas deviné.
        harness.get_by_role_and_label(Role::TextInput, "Constructeur").click();
        harness.run_steps(1);
        harness.get_by_role_and_label(Role::TextInput, "Constructeur").type_text("Robe");
        harness.run_steps(2);
        // Le modèle reprend le nom de la fiche ; on le ramène au nom d'origine.
        harness.get_by_role_and_label(Role::TextInput, "Modèle").click();
        harness.run_steps(1);
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.run_steps(1);
        harness.get_by_role_and_label(Role::TextInput, "Modèle").type_text("Robin LEDBeam 350");
        harness.run_steps(2);
        harness.get_by_label("Rangée sous robe/robin-ledbeam-350");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("import-fixture.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        // Même clé que la fiche livrée : il faut cocher « Remplacer ».
        harness.get_by_label("Importer").click();
        harness.run_steps(2);
        assert!(harness.state().fixtures_view.import.is_some(), "pas sans cocher Remplacer");
        harness.get_by_label("Remplacer la fiche livrée avec Folie de même nom").click();
        harness.run_steps(1);
        harness.get_by_label("Importer").click();
        harness.run_steps(3);

        let app = harness.state();
        assert!(app.fixtures_view.import.is_none());
        assert!(data.join("library/robe/robin-ledbeam-350.json").exists());
        let fixture = app.library.get("robe/robin-ledbeam-350").unwrap();
        assert_eq!(fixture.name, "Robin LEDBeam 350 corrigée");
        assert!(app.library.is_user("robe/robin-ledbeam-350"));
        harness.get_by_label("Fiche robe/robin-ledbeam-350 rangée dans votre bibliothèque");
        // Elle est le type proposé pour patcher.
        assert_eq!(app.fixtures_view.form.fixture_type, "robe/robin-ledbeam-350");
    }

    /// Un faux site OFL : une fiche, son constructeur.
    struct FakeOfl;

    impl crate::ofl_online::Source for FakeOfl {
        fn search(&self, query: &str) -> Result<Vec<crate::ofl_online::Hit>, String> {
            let hit = crate::ofl_online::Hit { key: "starway/suprakolor-essai".into(), name: "Starway SupraKolor Essai".into() };
            Ok(if query.to_lowercase().contains("supra") { vec![hit] } else { Vec::new() })
        }
        fn fixture(&self, key: &str) -> Result<String, String> {
            assert_eq!(key, "starway/suprakolor-essai");
            let builtin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../library/starway/suprakolor-hd.json");
            Ok(std::fs::read_to_string(builtin).unwrap().replacen("SupraKolor HD", "SupraKolor Essai", 1))
        }
        fn manufacturers(&self) -> Result<std::collections::BTreeMap<String, String>, String> {
            Ok([("starway".to_string(), "Starway".to_string())].into())
        }
        /// Une copie d'OFL réduite à deux fiches, dont une que Folie ne sait pas lire.
        fn download_all(&self) -> Result<Vec<u8>, String> {
            use std::io::Write;
            let builtin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../library/generique/led-rgb.json");
            let par = std::fs::read_to_string(builtin).unwrap().replacen("LED RGB", "Par Essai", 1);
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            let options = zip::write::SimpleFileOptions::default();
            for (name, text) in [
                ("manufacturers.json", r#"{"acme": {"name": "ACME"}}"#.to_string()),
                ("acme/par-essai.json", par),
                ("acme/cassee.json", r#"{"name": "Cassée", "modes": []}"#.to_string()),
            ] {
                zip.start_file(name, options).unwrap();
                zip.write_all(text.as_bytes()).unwrap();
            }
            Ok(zip.finish().unwrap().into_inner())
        }
    }

    /// Patch : recherche d'un type dans la bibliothèque (constructeur, nombre de canaux),
    /// puis mise à jour d'Open Fixture Library depuis le (faux) site.
    #[test]
    fn patch_type_search_and_library_update() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("donnees");
        let mut harness = harness(Storage::at(&data));
        harness.state_mut().fixtures_view.ofl_source = std::sync::Arc::new(FakeOfl);
        harness.get_by_label_contains("fiches · OFL du 26/11/2026");

        harness.get_by_role_and_label(Role::ComboBox, "Type").click();
        harness.run_steps(2);
        let all = format!("{} fiches", harness.state().library.len());
        harness.get_by_label(&all); // tout est listé avant de chercher
        harness.get_by_role_and_label(Role::TextInput, "Chercher").type_text("martin mac 14");
        harness.run_steps(3);
        assert!(harness.query_by_label("Martin MAC Aura").is_some(), "14 canaux en mode Standard");
        assert!(harness.query_by_label("Martin MAC Viper Wash (DX)").is_none(), "pas de mode à 14 canaux");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let image = harness.render().expect("rendu");
            let window = image::imageops::crop_imm(&image, 990, 20, 720, 640).to_image();
            window.save(std::path::Path::new(&dir).join("patch-type-search.png")).expect("écriture de l'image");
        }
        harness.get_by_label("Martin MAC Aura").click();
        harness.run_steps(2);
        assert_eq!(harness.state().fixtures_view.form.fixture_type, "martin/mac-aura");

        harness.get_by_label("Mettre à jour la bibliothèque").click();
        until(&mut harness, |app| app.library.entry("acme/par-essai").is_some());
        harness.run_steps(2);
        harness.get_by_label("Open Fixture Library à jour : 1 fiche (1 illisible pour Folie, écartée)");
        let library = &harness.state().library;
        assert!(data.join("library/ofl.zip").is_file());
        assert!(library.ofl().unwrap().downloaded);
        assert_eq!(library.entry("acme/par-essai").unwrap().manufacturer, "ACME");
        assert!(library.entry("martin/rush-mh-6-wash").is_some(), "fiches de Folie gardées");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let image = harness.render().expect("rendu");
            let window = image::imageops::crop_imm(&image, 990, 20, 720, 400).to_image();
            window.save(std::path::Path::new(&dir).join("patch-library-update.png")).expect("écriture de l'image");
        }
    }

    /// Attend la réponse du fil de recherche.
    fn until(harness: &mut Harness<'_, FolieApp>, done: impl Fn(&FolieApp) -> bool) {
        for _ in 0..100 {
            harness.run_steps(1);
            if done(harness.state()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("délai dépassé");
    }

    /// Une fiche GDTF : convertie, constructeur repris de la fiche, rangée comme une fiche OFL.
    #[test]
    fn import_a_gdtf_fixture() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("donnees");
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../folie-fixture/testdata/gdtf/BlenderDMX@RysyParLED@version7.gdtf");
        let mut harness = harness(Storage::at(&data));
        {
            let app = harness.state_mut();
            let library = app.library.clone();
            app.fixtures_view.begin_import(std::path::Path::new(file), &library);
        }
        harness.run_steps(3);
        harness.get_by_label("Convertie depuis GDTF");
        harness.get_by_label("RGBW : 6 canaux");
        harness.get_by_label("Rangée sous blenderdmx/rysyparled");
        harness.get_by_label("Importer").click();
        harness.run_steps(3);
        let fixture = harness.state().library.get("blenderdmx/rysyparled").unwrap();
        assert_eq!(fixture.manufacturer, "BlenderDMX");
        assert!(data.join("library/blenderdmx/rysyparled.json").exists(), "rangée au format OFL");
    }

    /// Une fiche QLC+ : convertie, constructeur repris de la fiche, rangée au format OFL.
    #[test]
    fn import_a_qlcplus_fixture() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("donnees");
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../folie-fixture/testdata/qxf/Eurolite-THA-100F-COB.qxf");
        let mut harness = harness(Storage::at(&data));
        {
            let app = harness.state_mut();
            let library = app.library.clone();
            app.fixtures_view.begin_import(std::path::Path::new(file), &library);
        }
        harness.run_steps(3);
        harness.get_by_label("Convertie depuis QLC+");
        harness.get_by_label("3-Channel : 3 canaux");
        harness.get_by_label("Rangée sous eurolite/tha-100f-cob");
        // L'appareil est déjà livré (fiches QLC+) : on choisit de le remplacer par sa fiche.
        harness.get_by_label("Remplacer la fiche livrée avec Folie de même nom").click();
        harness.run_steps(2);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            harness.render().expect("rendu").save(std::path::Path::new(&dir).join("import-qxf.png")).unwrap();
        }
        harness.get_by_label("Importer").click();
        harness.run_steps(3);
        let fixture = harness.state().library.get("eurolite/tha-100f-cob").unwrap();
        assert_eq!(fixture.manufacturer, "Eurolite");
        assert!(harness.state().library.is_user("eurolite/tha-100f-cob"));
        assert!(data.join("library/eurolite/tha-100f-cob.json").exists(), "rangée au format OFL");
    }

    /// Fiche livrée modifiée dans l'éditeur : un canal renommé, enregistrée comme fiche à soi
    /// qui remplace l'originale, et le mode suit le nouveau nom.
    #[test]
    fn edit_a_builtin_fixture() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("donnees");
        let mut harness = harness(Storage::at(&data));
        choose_type(&mut harness, "Starway SupraKolor HD");
        harness.run_steps(2);
        harness.get_by_label("Modifier la fiche…").click();
        harness.run_steps(3);
        assert!(harness.state().windows.workspace.is_open(WindowKind::FixtureEditor));
        harness.get_by_label("starway/suprakolor-hd · remplacera la fiche livrée");
        harness.get_by_label("White").click();
        harness.run_steps(2);
        let name = harness.get_by_role_and_label(Role::TextInput, "Nom du canal");
        name.click();
        harness.run_steps(1);
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.run_steps(1);
        harness.get_by_role_and_label(Role::TextInput, "Nom du canal").type_text("Blanc");
        harness.key_press(egui::Key::Enter);
        harness.run_steps(3);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("fixture-editor.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("Enregistrer").click();
        harness.run_steps(3);
        let app = harness.state();
        assert!(app.library.is_user("starway/suprakolor-hd"));
        let fixture = app.library.get("starway/suprakolor-hd").unwrap();
        assert!(fixture.modes[0].parameters.iter().any(|p| p.name == "Blanc"), "le mode suit le nouveau nom");
        assert!(data.join("library/starway/suprakolor-hd.json").exists());
    }

    /// Une fiche créée de zéro : un canal ajouté au mode, enregistrée sous son constructeur.
    #[test]
    fn create_a_fixture_in_the_editor() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("donnees");
        let mut harness = harness(Storage::at(&data));
        harness.get_by_label("Nouvelle fiche…").click();
        harness.run_steps(3);
        let field = |h: &mut Harness<'_, FolieApp>, label: &str, text: &str| {
            h.get_by_role_and_label(Role::TextInput, label).click();
            h.run_steps(1);
            h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
            h.run_steps(1);
            h.get_by_role_and_label(Role::TextInput, label).type_text(text);
            h.run_steps(1);
        };
        field(&mut harness, "Constructeur", "Maison");
        field(&mut harness, "Modèle (fichier)", "par-atelier");
        field(&mut harness, "Nom", "Par atelier");
        harness.get_by_label("Nouveau canal").click();
        harness.run_steps(2);
        harness.get_by_label("Modes").click();
        harness.run_steps(2);
        harness.get_by_role_and_label(Role::ComboBox, "Ajouter au mode").click();
        harness.run_steps(2);
        harness.get_by_label("Canal").click();
        harness.run_steps(2);
        harness.get_by_label("Enregistrer").click();
        harness.run_steps(3);
        let fixture = harness.state().library.get("maison/par-atelier").unwrap().clone();
        assert_eq!((fixture.manufacturer.as_str(), fixture.name.as_str()), ("Maison", "Par atelier"));
        assert_eq!(fixture.modes[0].footprint, 2, "Dimmer et le canal ajouté");
    }

    /// Une barre de 4 cellules : canal modèle, cellules ajoutées au mode, 4 têtes au patch.
    #[test]
    fn create_a_multi_cell_fixture() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("donnees");
        let mut harness = harness(Storage::at(&data));
        harness.get_by_label("Nouvelle fiche…").click();
        harness.run_steps(3);
        harness.get_by_role_and_label(Role::TextInput, "Constructeur").click();
        harness.run_steps(1);
        harness.get_by_role_and_label(Role::TextInput, "Constructeur").type_text("Maison");
        harness.get_by_label("Cellules").click();
        harness.run_steps(2);
        harness.get_by_label("Nouveau canal modèle").click();
        harness.run_steps(2);
        harness.state_mut().fixture_editor.session.as_mut().unwrap().doc.set_cell_count(4);
        harness.get_by_label("Modes").click();
        harness.run_steps(2);
        harness.get_by_label("Ajouter les cellules (cellule par cellule)").click();
        harness.run_steps(3);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("fixture-editor-modes.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("Enregistrer").click();
        harness.run_steps(3);
        let fixture = harness.state().library.get("maison/nouvelle-fiche").unwrap().clone();
        assert_eq!(fixture.modes[0].heads.len(), 4);
        assert_eq!(fixture.modes[0].footprint, 5, "Dimmer général et 4 cellules");
    }

    /// MIDI : apprentissage d'une note, associée au Go de l'executor 1, qui lance la cue.
    #[test]
    fn learn_a_midi_control() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("donnees");
        let mut harness = harness(Storage::at(&data));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 1);
        command(&mut harness, "Fixture 1 At 50");
        command(&mut harness, "Store Cue 1");
        command(&mut harness, "ClearAll");
        {
            let app = harness.state_mut();
            // Pas de vrai port dans les tests : les messages sont injectés.
            app.midi_settings.inputs = vec!["(aucun port)".into()];
            app.windows.open(WindowKind::Midi);
        }
        harness.run_steps(3);
        harness.get_by_label("MIDI actif").click();
        harness.run_steps(2);
        assert!(harness.state().midi.is_some(), "MIDI ouvert");
        harness.get_by_label("Nouvelle association").click();
        harness.run_steps(2);
        harness.state().midi.as_ref().unwrap().inject(&[0x90, 36, 100]);
        harness.run_steps(3);
        let mappings = harness.state().midi_settings.mappings.clone();
        assert_eq!(mappings.len(), 1);
        assert_eq!(mappings[0].control, folie_remote::midi::Control::Note { channel: 0, number: 36 });
        // Fader par défaut ; on choisit Go.
        harness.state_mut().midi_settings.mappings[0].target = folie_remote::midi::Target::Go { slot: 1 };
        harness.state_mut().midi_mappings_changed_for_tests();
        harness.state().midi.as_ref().unwrap().inject(&[0x90, 36, 100]);
        settle(&mut harness);
        let executor = harness.state().console.executor_at(1);
        assert_eq!(harness.state().snapshot.executors.get(&executor).and_then(|s| s.cue), Some(0), "Go par la note");
        assert!(Storage::at(&data).midi().enabled, "gardé pour la prochaine fois");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("midi.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
    }

    /// Profil MiniLab 3 chargé depuis la fenêtre MIDI : son fader 1 (CC 82) mène l'executor 1.
    #[test]
    fn load_the_minilab_profile() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = harness(Storage::at(&dir.path().join("donnees")));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 1);
        command(&mut harness, "Fixture 1 At 50");
        command(&mut harness, "Store Cue 1");
        command(&mut harness, "ClearAll");
        {
            let app = harness.state_mut();
            app.midi_settings.inputs = vec!["(aucun port)".into()];
            app.midi_settings.enabled = true;
            app.midi_changed();
            app.windows.open(WindowKind::Midi);
        }
        harness.run_steps(3);
        harness.get_by_role_and_label(Role::ComboBox, "Profil").click();
        harness.run_steps(2);
        harness.get_by_label("Arturia MiniLab 3").click();
        harness.run_steps(2);
        assert_eq!(harness.state().midi_settings.mappings.len(), 34);
        harness.state().midi.as_ref().unwrap().inject(&[0xB0, 82, 64]);
        settle(&mut harness);
        let executor = harness.state().console.executor_at(1);
        let level = harness.state().snapshot.executors.get(&executor).map(|s| s.level).unwrap();
        assert!((level - 64.0 / 127.0).abs() < 1e-3, "fader 1 du MiniLab : {level}");
        // Encodeur principal : un cran à droite (65), page 2 ; deux à gauche (63), page 1.
        let midi = harness.state().midi.as_ref().unwrap();
        midi.inject(&[0xB0, 114, 65]);
        harness.run_steps(2);
        assert_eq!(harness.state().console.page(), 2);
        let midi = harness.state().midi.as_ref().unwrap();
        midi.inject(&[0xB0, 114, 63]);
        midi.inject(&[0xB0, 114, 63]);
        harness.run_steps(2);
        assert_eq!(harness.state().console.page(), 1, "pas en dessous de la page 1");
    }

    /// Un WAV de `seconds` secondes (La 440, mono 16 bits, 44,1 kHz).
    fn write_wav(path: &std::path::Path, seconds: f32) {
        let rate = 44_100u32;
        let count = (rate as f32 * seconds) as u32;
        let mut wav = Vec::new();
        let data_len = count * 2;
        wav.extend(b"RIFF");
        wav.extend((36 + data_len).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(rate.to_le_bytes());
        wav.extend((rate * 2).to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(data_len.to_le_bytes());
        for i in 0..count {
            let s = ((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 12_000.0) as i16;
            wav.extend(s.to_le_bytes());
        }
        std::fs::write(path, wav).unwrap();
    }

    /// Fenêtre Sons : import d'un fichier, chargement, écoute, point de sortie ; une cue
    /// lance le son par sa commande « Au départ ».
    #[test]
    fn import_and_play_a_sound() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("pluie.wav");
        write_wav(&wav, 2.0);
        let mut harness = harness(Storage::at(&dir.path().join("donnees")));
        {
            let app = harness.state_mut();
            app.windows.open(WindowKind::Sounds);
            assert_eq!(app.import_sounds(std::slice::from_ref(&wav)), Some(1));
            app.sounds_view.selected = Some(1);
        }
        // Chargement en arrière-plan.
        let start = std::time::Instant::now();
        loop {
            harness.run_steps(1);
            let app = harness.state();
            if matches!(app.playback.clip(&app.console.show.sounds[&1]), Some(crate::playback_sound::ClipState::Ready { .. })) {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "chargement trop long");
            std::thread::sleep(Duration::from_millis(20));
        }
        harness.run_steps(2);
        harness.get_by_label("1  pluie  0:02.0"); // numéro, nom, durée dans la liste
        harness.state_mut().console.show.sounds.get_mut(&1).unwrap().end = Some(1.5);
        harness.get_by_label("Écouter").click();
        harness.run_steps(2);
        harness.get_by_label("Son 1 « pluie » lancé");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("sounds.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        // Le mélangeur muet joue : 1 s plus tard, on est à 1 s ; à 1,5 s, le son s'arrête.
        let mixer = harness.state_mut().playback.silent_mixer().unwrap();
        assert!(mixer.is_playing(1));
        let mut block = vec![0.0; 48_000 * 2];
        mixer.render(&mut block, 2);
        assert!((mixer.positions()[&1] - 1.0).abs() < 1e-6);
        mixer.render(&mut block, 2);
        assert!(!mixer.is_playing(1), "arrêté au point de sortie");

        // Une cue lance le son.
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 1);
        command(&mut harness, "Fixture 1 At 50");
        command(&mut harness, "Store Cue 1");
        command(&mut harness, "ClearAll");
        harness.state_mut().console.set_cue_command(folie_show::CueNumber::whole(1), "Sound 1").unwrap();
        command(&mut harness, "Go");
        settle(&mut harness);
        settle(&mut harness);
        assert!(harness.state_mut().playback.silent_mixer().unwrap().is_playing(1), "lancé par la cue");

        // Retour du volume à 0 dB : bouton, puis double-clic sur le curseur.
        harness.state_mut().console.show.sounds.get_mut(&1).unwrap().gain_db = -12.0;
        harness.run_steps(2);
        harness.get_by_label("0 dB").click();
        harness.run_steps(2);
        assert_eq!(harness.state().console.show.sounds[&1].gain_db, 0.0);
        harness.state_mut().console.show.sounds.get_mut(&1).unwrap().gain_db = -12.0;
        harness.run_steps(2);
        harness.get_by_role_and_label(Role::Slider, "Volume").click_modifiers(egui::Modifiers::ALT);
        harness.run_steps(2);
        assert_eq!(harness.state().console.show.sounds[&1].gain_db, 0.0, "Option-clic sur le volume");
        harness.state_mut().console.show.sounds.get_mut(&1).unwrap().gain_db = -12.0;
        harness.run_steps(2);
        // Les deux clics dans la même image (le harnais espace sinon ses événements de 0,25 s).
        let pos = harness.get_by_role_and_label(Role::Slider, "Volume").rect().center();
        harness.hover_at(pos);
        harness.run_steps(1);
        for pressed in [true, false, true, false] {
            let click = egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            harness.input_mut().events.push(click);
        }
        harness.run_steps(2);
        assert_eq!(harness.state().console.show.sounds[&1].gain_db, 0.0, "double-clic sur le volume");

        // La séquence suit le son 1 : la cue 2, à 0,5 s, part quand la lecture y arrive.
        command(&mut harness, "Fixture 1 At 80");
        command(&mut harness, "Store Cue 2");
        command(&mut harness, "ClearAll");
        harness.state_mut().windows.open(WindowKind::Cues);
        harness.run_steps(3);
        harness.get_by_role_and_label(Role::ComboBox, "Suit").click();
        harness.run_steps(2);
        harness.get_by_label("son 1 « pluie »").click();
        harness.run_steps(2);
        let app = harness.state_mut();
        assert_eq!(app.console.selected_sequence().unwrap().1.follows_sound, Some(1));
        app.console.set_cue_timecode(folie_show::CueNumber::whole(2), Some(0.5)).unwrap();
        let executor = app.console.selected_executor();
        let mixer = app.playback.silent_mixer().unwrap();
        mixer.apply(folie_audio::player::Command::Stop { id: 1, fade: 0.0 });
        command(&mut harness, "Sound 1");
        settle(&mut harness);
        let mut block = vec![0.0; 2 * 24_000]; // 0,25 s à 48 kHz
        for _ in 0..3 {
            harness.state_mut().playback.silent_mixer().unwrap().render(&mut block, 2);
            settle(&mut harness);
        }
        assert_eq!(harness.state().snapshot.executors.get(&executor).and_then(|s| s.cue), Some(1), "cue 2 partie à 0,5 s");
        harness.get_by_label("Son 1 0:00:00.50 : cue 2 (executor 1)");
    }

    /// Un fichier déposé (egui ne fournit que le principe : chaque intégration a le sien).
    #[derive(Debug)]
    struct Dropped(std::path::PathBuf);

    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &std::path::Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            std::fs::read(&self.0).map_err(|e| e.to_string())
        }
    }

    /// Glisser-déposer sur la fenêtre Sons : un dossier (ses sons, sans le reste) et un
    /// fichier seul, ajoutés d'un coup aux premiers numéros libres.
    #[test]
    fn drop_sounds_and_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Acte 1");
        std::fs::create_dir_all(&folder).unwrap();
        write_wav(&folder.join("02 orage.wav"), 0.2);
        write_wav(&folder.join("01 pluie.wav"), 0.2);
        std::fs::write(folder.join("notes.txt"), "à lire").unwrap();
        std::fs::write(folder.join(".DS_Store"), "").unwrap();
        let single = dir.path().join("vent.wav");
        write_wav(&single, 0.2);
        let mut harness = harness(Storage::at(&dir.path().join("donnees")));
        harness.state_mut().windows.open(WindowKind::Sounds);
        harness.run_steps(2);
        let files: Vec<std::sync::Arc<dyn egui::DroppedFile + Send + Sync>> =
            vec![std::sync::Arc::new(Dropped(folder.clone())), std::sync::Arc::new(Dropped(single.clone()))];
        harness.input_mut().dropped_files = files;
        harness.run_steps(2);
        let names: Vec<String> = harness.state().console.show.sounds.values().map(|s| s.name.clone()).collect();
        assert_eq!(names, ["01 pluie", "02 orage", "vent"], "dans l'ordre, le texte et le fichier caché laissés de côté");
        harness.get_by_label("3 son(s) ajouté(s), 1 fichier(s) ignoré(s)");
        assert!(harness.state().file.dirty);
    }

    /// Groupes d'exclusion (un son coupe les autres de son groupe), zoom sur la forme
    /// d'onde, et liste réordonnée à la souris avec renumérotation des références.
    #[test]
    fn sound_groups_zoom_and_reorder() {
        let dir = tempfile::tempdir().unwrap();
        let files: Vec<_> = ["pluie", "orage", "vent"].iter().map(|n| dir.path().join(format!("{n}.wav"))).collect();
        for f in &files {
            write_wav(f, 2.0);
        }
        let mut harness = harness(Storage::at(&dir.path().join("donnees")));
        {
            let app = harness.state_mut();
            app.windows.open(WindowKind::Sounds);
            app.import_sounds(&files);
            app.sounds_view.selected = Some(1);
        }
        let start = std::time::Instant::now();
        while !harness.state().console.show.sounds.values().all(|s| {
            matches!(harness.state().playback.clip(s), Some(crate::playback_sound::ClipState::Ready { .. }))
        }) {
            harness.run_steps(1);
            assert!(start.elapsed() < Duration::from_secs(10), "chargement trop long");
            std::thread::sleep(Duration::from_millis(20));
        }
        harness.run_steps(2);

        // Groupe 1 pour la pluie, réglé dans la fenêtre, puis pour l'orage.
        harness.get_by_role_and_label(Role::SpinButton, "Groupe").focus();
        harness.run_steps(1);
        harness.get_by_role_and_label(Role::SpinButton, "Groupe").type_text("1");
        harness.run_steps(1);
        harness.key_press(egui::Key::Enter);
        harness.run_steps(2);
        assert_eq!(harness.state().console.show.sounds[&1].group, 1);
        harness.state_mut().console.show.sounds.get_mut(&2).unwrap().group = 1;
        harness.run_steps(2);
        harness.get_by_label("1  pluie  0:02.0  G1");
        harness.get_by_label("coupe 1 autre(s) son(s)");
        command(&mut harness, "Sound 1");
        command(&mut harness, "Sound 3");
        command(&mut harness, "Sound 2");
        let mixer = harness.state_mut().playback.silent_mixer().unwrap();
        let mut block = vec![0.0; 480 * 2];
        mixer.render(&mut block, 2); // 10 ms : le fondu anti-clic est passé
        assert!(!mixer.is_playing(1), "coupé par l'orage, du même groupe");
        assert!(mixer.is_playing(2) && mixer.is_playing(3), "le vent n'a pas de groupe");

        // Zoom : boutons, puis Cmd + molette (ou pincer) sur la forme d'onde.
        harness.get_by_label("Zoom avant").click();
        harness.run_steps(2);
        let zoom = harness.state().sounds_view.zoom.unwrap();
        assert!((zoom.span - 1.0).abs() < 1e-3 && (zoom.from - 0.5).abs() < 1e-3, "{zoom:?}");
        harness.get_by_label("0:00.5 à 0:01.5");
        harness.get_by_label("Tout").click();
        harness.run_steps(2);
        assert!((harness.state().sounds_view.zoom.unwrap().span - 2.0).abs() < 1e-3);
        let wave = harness.get_by_label("Forme d'onde : glisser les points d'entrée et de sortie").rect();
        harness.hover_at(wave.left_center() + egui::vec2(wave.width() / 4.0, 0.0));
        harness.run_steps(1);
        harness.event(egui::Event::Zoom(4.0));
        harness.run_steps(2);
        let zoom = harness.state().sounds_view.zoom.unwrap();
        assert!((zoom.span - 0.5).abs() < 1e-3, "{zoom:?}");
        assert!((zoom.from - 0.375).abs() < 1e-3, "le temps sous la souris (0,5 s) n'a pas bougé : {zoom:?}");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("sounds-zoom.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        // Le vent (3) glissé en tête de liste : il devient le son 1, et la cue qui
        // lançait « Sound 3 » le lance toujours.
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 1);
        command(&mut harness, "Fixture 1 At 50");
        command(&mut harness, "Store Cue 1");
        harness.state_mut().console.set_cue_command(folie_show::CueNumber::whole(1), "Sound 3; Sound 1 Off").unwrap();
        harness.run_steps(2);
        let from = harness.get_by_label("3  vent  0:02.0").rect().center();
        let to = harness.get_by_label("1  pluie  0:02.0  G1").rect().center_top() + egui::vec2(0.0, 2.0);
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        harness.hover_at(from);
        harness.run_steps(1);
        harness.event(button(from, true));
        harness.run_steps(1);
        for i in 1..=6 {
            harness.event(egui::Event::PointerMoved(from + (to - from) * (i as f32 / 6.0)));
            harness.run_steps(1);
        }
        harness.event(button(to, false));
        harness.run_steps(2);
        let names: Vec<(u32, String)> = harness.state().console.show.sounds.iter().map(|(n, s)| (*n, s.name.clone())).collect();
        assert_eq!(names, [(1, "vent".to_string()), (2, "pluie".into()), (3, "orage".into())]);
        harness.get_by_label("Son 3 devenu le son 1, les suivants renumérotés");
        let cue = &harness.state().console.show.sequences.values().next().unwrap().cues[&folie_show::CueNumber::whole(1)];
        assert_eq!(cue.command, "Sound 1; Sound 2 Off");
        let mixer = harness.state_mut().playback.silent_mixer().unwrap();
        assert!(mixer.is_playing(1) && mixer.is_playing(3), "le vent et l'orage jouent sous leurs nouveaux numéros");
        assert!(harness.state().file.dirty);
    }

    /// Pré-écoute : « Écouter » joue dans le casque et pas en salle, un clic sur la forme
    /// d'onde écoute depuis ce point, « En salle » lance le son pour le public.
    #[test]
    fn preview_in_headphones() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("pluie.wav");
        write_wav(&wav, 2.0);
        let mut harness = harness(Storage::at(&dir.path().join("donnees")));
        {
            let app = harness.state_mut();
            app.windows.open(WindowKind::Sounds);
            app.import_sounds(std::slice::from_ref(&wav));
            app.sounds_view.selected = Some(1);
        }
        let start = std::time::Instant::now();
        while !matches!(harness.state().playback.clip(&harness.state().console.show.sounds[&1]), Some(crate::playback_sound::ClipState::Ready { .. })) {
            harness.run_steps(1);
            assert!(start.elapsed() < Duration::from_secs(10), "chargement trop long");
            std::thread::sleep(Duration::from_millis(20));
        }
        harness.run_steps(2);
        harness.get_by_label("sans pré-écoute, « Écouter » joue en salle");
        assert!(harness.query_by_label("En salle").is_none());
        harness.state_mut().playback.set_preview_device("Casque".into());
        harness.run_steps(2);
        assert_eq!(harness.query_all_by_label("ouverte : muet (2 sorties)").count(), 2, "salle et pré-écoute ouvertes");

        harness.get_by_label("Écouter").click();
        harness.run_steps(2);
        let preview_id = folie_audio::player::PREVIEW | 1;
        assert!(harness.state_mut().playback.silent_preview().unwrap().is_playing(preview_id), "dans le casque");
        assert!(!harness.state_mut().playback.silent_mixer().unwrap().is_playing(1), "la salle n'entend rien");
        harness.get_by_label("casque 0:00.0");

        // Clic aux trois quarts de la forme d'onde : écoute depuis 1,5 s.
        let wave = harness.get_by_label("Forme d'onde : glisser les points d'entrée et de sortie").rect();
        let at = wave.left_center() + egui::vec2(wave.width() * 0.75, 0.0);
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        harness.hover_at(at);
        harness.run_steps(1);
        harness.event(button(true));
        harness.event(button(false));
        harness.run_steps(2);
        let (number, t) = harness.state().playback.preview_position().unwrap();
        assert!(number == 1 && (t - 1.5).abs() < 0.01, "depuis 1,5 s : {t}");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("sounds-preview.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        assert_eq!(harness.state().console.show.sounds[&1].start, 0.0, "un clic ne déplace pas l'entrée");

        harness.get_by_label("En salle").click();
        harness.run_steps(2);
        assert!(harness.state_mut().playback.silent_mixer().unwrap().is_playing(1), "en salle");
        harness.get_by_label("Arrêter").click();
        harness.run_steps(2);
        let playback = &mut harness.state_mut().playback;
        let mut block = vec![0.0; 48_000 * 2];
        playback.silent_preview().unwrap().render(&mut block, 2);
        playback.silent_mixer().unwrap().render(&mut block, 2);
        assert!(!playback.silent_preview().unwrap().is_playing(preview_id) && !playback.silent_mixer().unwrap().is_playing(1), "tout arrêté");
        assert_eq!(harness.state().file.storage.sound_preview_output(), "", "réglé par le code, pas par la liste : rien d'enregistré");

        // Un casque à 44,1 kHz (salle à 48) : le fichier est refait pour lui, puis joué.
        let playback = &mut harness.state_mut().playback;
        playback.preview.silent_rate = 44_100;
        playback.set_preview_device("Casque".into());
        harness.get_by_label("Écouter").click();
        let start = std::time::Instant::now();
        while harness.state().playback.preview_position().is_none() {
            harness.run_steps(1);
            assert!(start.elapsed() < Duration::from_secs(10), "rééchantillonnage trop long");
            std::thread::sleep(Duration::from_millis(20));
        }
        let mixer = harness.state_mut().playback.silent_preview().unwrap();
        let mut block = vec![0.0; 44_100 * 2];
        mixer.render(&mut block, 2);
        assert!((mixer.positions()[&preview_id] - 1.0).abs() < 1e-3, "1 s jouée en 44 100 images : {:?}", mixer.positions());
    }

    /// Carte à plusieurs sorties : chaque son sur sa paire, et la pré-écoute sur une autre
    /// paire de la même carte (un seul flux), que « Sound Off » ne coupe pas.
    #[test]
    fn preview_on_other_outputs_of_the_same_card() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("pluie.wav");
        write_wav(&wav, 2.0);
        let mut harness = harness(Storage::at(&dir.path().join("donnees")));
        {
            let app = harness.state_mut();
            app.playback.silent_channels = 6;
            app.windows.open(WindowKind::Sounds);
            app.import_sounds(std::slice::from_ref(&wav));
            app.sounds_view.selected = Some(1);
        }
        let start = std::time::Instant::now();
        while !matches!(harness.state().playback.clip(&harness.state().console.show.sounds[&1]), Some(crate::playback_sound::ClipState::Ready { .. })) {
            harness.run_steps(1);
            assert!(start.elapsed() < Duration::from_secs(10), "chargement trop long");
            std::thread::sleep(Duration::from_millis(20));
        }
        harness.run_steps(2);
        harness.get_by_label("ouverte : muet (6 sorties)");

        // Le son part sur 5-6.
        harness.get_by_role_and_label(Role::ComboBox, "Sorties").click();
        harness.run_steps(2);
        harness.get_by_label("5-6").click();
        harness.run_steps(2);
        assert_eq!(harness.state().console.show.sounds[&1].pair, 2);

        // Pré-écoute sur la carte de la salle (la muette, absente de la liste des cartes) :
        // d'abord en 1-2 (prévenu), puis en 3-4.
        harness.state_mut().playback.set_preview_device("muet".into());
        harness.run_steps(2);
        assert!(harness.state().playback.preview_shares_output());
        harness.get_by_label("mêmes sorties (1-2) que des sons de la salle : la salle entendra");
        harness.get_by_role_and_label(Role::ComboBox, "sorties").click();
        harness.run_steps(2);
        harness.get_by_label("3-4").click();
        harness.run_steps(2);
        harness.get_by_label("sur la carte de la salle, sorties 3-4");
        assert_eq!(harness.state().file.storage.sound_preview_pair(), 1, "retenue");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("sounds-outputs.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        harness.get_by_label("Écouter").click();
        harness.run_steps(2);
        harness.get_by_label("En salle").click();
        harness.run_steps(2);
        let playback = &mut harness.state_mut().playback;
        assert_eq!(playback.preview_position().map(|(n, _)| n), Some(1));
        assert_eq!(playback.positions().keys().copied().collect::<Vec<_>>(), [1], "la salle ne voit pas la pré-écoute");
        let mixer = playback.silent_mixer().unwrap();
        let mut block = vec![0.0; 6 * 10];
        mixer.render(&mut block, 6);
        let used: Vec<bool> = (0..6).map(|c| block.chunks(6).any(|f| f[c] != 0.0)).collect();
        assert_eq!(used, [false, false, true, true, true, true], "casque en 3-4, salle en 5-6, rien en 1-2");

        command(&mut harness, "Sound Off");
        let playback = &mut harness.state_mut().playback;
        assert!(playback.positions().is_empty(), "salle arrêtée");
        assert!(playback.preview_position().is_some(), "le casque continue");
    }

    /// Enchaînement : la pluie passe la main à l'orage en fondu croisé, l'orage au vent à
    /// la fin ; un seul « Sound 1 » joue toute la chaîne.
    #[test]
    fn sounds_play_one_after_another() {
        let dir = tempfile::tempdir().unwrap();
        let files: Vec<_> = ["pluie", "orage", "vent"].iter().map(|n| dir.path().join(format!("{n}.wav"))).collect();
        for f in &files {
            write_wav(f, 0.5);
        }
        let mut harness = harness(Storage::at(&dir.path().join("donnees")));
        {
            let app = harness.state_mut();
            app.windows.open(WindowKind::Sounds);
            app.import_sounds(&files);
            app.sounds_view.selected = Some(1);
        }
        let start = std::time::Instant::now();
        while !harness.state().console.show.sounds.values().all(|s| {
            matches!(harness.state().playback.clip(s), Some(crate::playback_sound::ClipState::Ready { .. }))
        }) {
            harness.run_steps(1);
            assert!(start.elapsed() < Duration::from_secs(10), "chargement trop long");
            std::thread::sleep(Duration::from_millis(20));
        }
        harness.run_steps(2);

        // Dans la fenêtre : Puis l'orage, en fondu croisé.
        harness.get_by_role_and_label(Role::ComboBox, "Puis").click();
        harness.run_steps(2);
        harness.get_by_label("2  orage").click();
        harness.run_steps(2);
        harness.get_by_role_and_label(Role::ComboBox, "Enchaînement").click();
        harness.run_steps(2);
        harness.get_by_label("en fondu croisé").click();
        harness.run_steps(2);
        let transition = harness.state().console.show.sounds[&1].transition;
        assert_eq!(harness.state().console.show.sounds[&1].then, Some(2));
        assert!(matches!(transition, folie_show::media::Transition::Crossfade(_)), "{transition:?}");
        harness.get_by_label("1  pluie  0:00.5  puis 2");
        {
            let sounds = &mut harness.state_mut().console.show.sounds;
            sounds.get_mut(&1).unwrap().transition = folie_show::media::Transition::Crossfade(0.1);
            sounds.get_mut(&2).unwrap().then = Some(3);
        }
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            harness.run_steps(2);
            let path = std::path::Path::new(&dir).join("sounds-chain.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        command(&mut harness, "Sound 1");
        let mut block = vec![0.0; 2 * 4800]; // 0,1 s
        let mut render = |harness: &mut Harness<'_, FolieApp>, blocks: usize| {
            for _ in 0..blocks {
                harness.state_mut().playback.silent_mixer().unwrap().render(&mut block, 2);
            }
            harness.run_steps(1); // l'interface voit qui est parti, et prépare la suite
            harness.state().playback.positions()
        };
        let playing = render(&mut harness, 4);
        assert!(playing.contains_key(&1) && !playing.contains_key(&2), "{playing:?}");
        // Le 1 arrive au bout (il disparaît au bloc suivant) ; le 2 a déjà 0,1 s.
        let playing = render(&mut harness, 1);
        assert!((playing[&2] - 0.1).abs() < 1e-3, "fondu croisé de 0,1 s avant la fin : {playing:?}");
        let playing = render(&mut harness, 4);
        assert!(!playing.contains_key(&1) && playing.contains_key(&2), "{playing:?}");
        // L'orage (parti à 0,4 s) finit pile à 0,9 s : le vent part sans blanc.
        let playing = render(&mut harness, 1);
        assert!(!playing.contains_key(&2) && (playing[&3] - 0.1).abs() < 1e-3, "le vent à la fin de l'orage : {playing:?}");

        // Arrêté à la main : rien ne suit.
        harness.state_mut().console.show.sounds.get_mut(&3).unwrap().then = Some(1);
        let sounds = harness.state().console.show.sounds.clone();
        harness.state_mut().playback.requeue(3, &sounds);
        command(&mut harness, "Sound 3 Off");
        let playing = render(&mut harness, 10);
        assert!(playing.is_empty(), "{playing:?}");
    }

    /// Aide des commandes : « ? » l'ouvre, la recherche filtre, un exemple cliqué passe
    /// dans la ligne de commande, F1 la referme.
    #[test]
    fn command_help() {
        let mut harness = harness(Storage::disabled());
        assert!(!harness.state().help.open);
        command(&mut harness, "?");
        assert!(harness.state().help.open, "« ? » ouvre l'aide");
        assert_eq!(harness.state().command_line.input, "", "et ne reste pas dans la ligne");
        harness.get_by_label("Abréviations");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("aide-complete.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_role_and_label(Role::TextInput, "Chercher").focus();
        harness.run_steps(1);
        harness.get_by_role_and_label(Role::TextInput, "Chercher").type_text("arrête en fondu");
        harness.run_steps(2);
        assert_eq!(harness.state().help.search, "arrête en fondu");
        assert!(harness.query_by_label("Abréviations").is_none(), "section sans « arrête en fondu » cachée");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("aide.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("Sound 3 Off Fade 2").click();
        harness.run_steps(2);
        assert_eq!(harness.state().command_line.input, "Sound 3 Off Fade 2");
        harness.key_press(egui::Key::F1);
        harness.run_steps(2);
        assert!(!harness.state().help.open, "F1 referme");
        harness.get_by_label("?").click();
        harness.run_steps(2);
        assert!(harness.state().help.open, "le bouton ? rouvre");
    }

    /// Marqueurs : un double-clic sur la forme d'onde en pose un ; quand la lecture en salle
    /// le passe, sa commande part. Une cue vide peut ne porter qu'une commande.
    #[test]
    fn sound_markers_fire_commands() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("pluie.wav");
        write_wav(&wav, 2.0);
        let mut harness = harness(Storage::at(&dir.path().join("donnees")));
        {
            let app = harness.state_mut();
            app.windows.open(WindowKind::Sounds);
            app.import_sounds(std::slice::from_ref(&wav));
            app.sounds_view.selected = Some(1);
        }
        let start = std::time::Instant::now();
        while !matches!(harness.state().playback.clip(&harness.state().console.show.sounds[&1]), Some(crate::playback_sound::ClipState::Ready { .. })) {
            harness.run_steps(1);
            assert!(start.elapsed() < Duration::from_secs(10), "chargement trop long");
            std::thread::sleep(Duration::from_millis(20));
        }
        harness.run_steps(2);
        harness.get_by_label("Un marqueur fait partir une commande (Go Executor 2, Macro 3, Sound 4…) quand la lecture en salle le passe.");

        // Double-clic au quart de la forme d'onde : un marqueur à 0,5 s.
        let wave = harness.get_by_label("Forme d'onde : glisser les points d'entrée et de sortie").rect();
        let at = wave.left_center() + egui::vec2(wave.width() * 0.25, 0.0);
        harness.hover_at(at);
        harness.run_steps(1);
        for pressed in [true, false, true, false] {
            let click = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            harness.input_mut().events.push(click);
        }
        harness.run_steps(2);
        let marker = harness.state().console.show.sounds[&1].markers[0].clone();
        assert!((marker.time - 0.5).abs() < 0.02, "{marker:?}");
        assert_eq!(marker.name, "Marqueur 1");
        harness.state_mut().console.show.sounds.get_mut(&1).unwrap().markers[0].command = "Tempo 90".into();
        harness.run_steps(2);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("sons-marqueurs.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        // La lecture en salle passe le marqueur : Tempo 90.
        command(&mut harness, "Sound 1");
        let mut block = vec![0.0; 2 * 4800]; // 0,1 s
        for _ in 0..4 {
            harness.state_mut().playback.silent_mixer().unwrap().render(&mut block, 2);
            harness.run_steps(1);
        }
        assert_eq!(harness.state().console.tempo(), 120.0, "pas encore à 0,4 s");
        for _ in 0..2 {
            harness.state_mut().playback.silent_mixer().unwrap().render(&mut block, 2);
            harness.run_steps(1);
        }
        assert_eq!(harness.state().console.tempo(), 90.0, "marqueur franchi");
        harness.get_by_label("Tempo 90.0 BPM");

        // Cue vide : programmer vide, elle ne porte qu'une commande.
        command(&mut harness, "Store Cue 5");
        harness.get_by_label("Cue 5 vide enregistrée sur l'executor 1 : donnez-lui une commande « Au départ »");
    }

    #[test]
    fn search_ofl_online_and_import() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("donnees");
        let mut harness = harness(Storage::at(&data));
        harness.state_mut().fixtures_view.ofl_source = std::sync::Arc::new(FakeOfl);
        harness.get_by_label("Rechercher en ligne…").click();
        harness.run_steps(2);
        assert!(harness.state().fixtures_view.online.is_some(), "boîte ouverte");
        harness.run_steps(2);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            harness.render().expect("rendu").save(std::path::Path::new(&dir).join("ofl-search.png")).unwrap();
        }
        harness.get_by_role_and_label(Role::TextInput, "Appareil").click();
        harness.run_steps(1);
        harness.get_by_role_and_label(Role::TextInput, "Appareil").type_text("supra");
        harness.run_steps(1);
        harness.get_by_label("Rechercher").click();
        let mut found = false;
        for _ in 0..100 {
            harness.run_steps(1);
            if harness.query_by_label("Starway SupraKolor Essai").is_some() {
                found = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(found, "résultat affiché");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            harness.render().expect("rendu").save(std::path::Path::new(&dir).join("ofl-results.png")).unwrap();
        }
        harness.get_by_label("Starway SupraKolor Essai").click();
        until(&mut harness, |app| app.fixtures_view.import.is_some());
        harness.run_steps(2);
        // Le constructeur vient du site : rangée sous sa clé OFL, rien à saisir.
        harness.get_by_label("Rangée sous starway/suprakolor-essai");
        harness.get_by_label("Importer").click();
        harness.run_steps(3);
        assert!(harness.state().library.is_user("starway/suprakolor-essai"));
        assert_eq!(harness.state().library.get("starway/suprakolor-essai").unwrap().manufacturer, "Starway");
    }

    #[test]
    fn saved_show_reopens_at_startup() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("donnees");
        let show_path = dir.path().join("concert.folie");

        let mut first = harness(Storage::at(&data));
        patch_with_form(&mut first, "Martin Rush MH 6 Wash", 2);
        assert!(first.state().file.dirty);
        assert!(first.state_mut().save_to(&dir.path().join("concert")), "extension ajoutée");
        assert!(show_path.exists());
        assert!(!first.state().file.dirty);
        first.run_steps(2);
        first.get_by_label("Enregistré");

        // Une modification : la barre du haut le signale, et un clic enregistre.
        command(&mut first, "Fixture 1 Thru 2");
        command(&mut first, r#"Store Group 1 "Tout""#);
        assert!(first.state().file.dirty);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("unsaved.png");
            first.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        first.get_by_label("Non enregistré").click();
        first.run_steps(2);
        assert!(!first.state().file.dirty, "enregistré dans concert.folie, sans dialogue");
        first.get_by_label("Enregistré");
        drop(first);

        let second = harness(Storage::at(&data));
        let app = second.state();
        assert_eq!(app.file.path.as_deref(), Some(show_path.as_path()));
        assert_eq!(app.console.show.patch.fixtures().len(), 2);
        assert!(!app.file.dirty);
        assert!(app.console.show.groups.contains_key(&1), "le groupe enregistré par le clic");
        assert_eq!(app.fixtures_view.form.first_id, 3, "le formulaire propose un numéro libre");
    }

    #[test]
    fn unsaved_changes_are_recovered_after_a_crash() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("donnees");

        let mut first = harness(Storage::at(&data));
        patch_with_form(&mut first, "Showtec Sunstrip Active MKII", 3);
        first.state_mut().autosave_now();
        drop(first); // fermeture brutale : rien n'a été enregistré

        let mut second = harness(Storage::at(&data));
        assert!(second.state().file.recovery.is_some());
        assert!(second.state().console.show.patch.fixtures().is_empty(), "rien n'est chargé sans accord");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("recovery.png");
            second.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        second.get_by_label("Récupérer").click();
        settle(&mut second);
        let app = second.state();
        assert_eq!(app.console.show.patch.fixtures().len(), 3);
        assert!(app.file.dirty, "les modifications récupérées restent à enregistrer");
        assert_eq!(app.snapshot.patch.fixtures().len(), 3, "le moteur a reçu le patch");
    }

    /// Bouton rouge de la fenêtre principale. Sur macOS, ⌘Q et « Quitter Folie-DMX »
    /// y sont renvoyés (`route_quit_to_main_window`).
    fn close_main_window(harness: &mut Harness<'_, FolieApp>) {
        let root = harness.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default();
        root.events.push(egui::ViewportEvent::Close);
        harness.run_steps(2);
    }

    fn has_autosave(data: &std::path::Path) -> bool {
        Storage::at(data).recovery().is_some()
    }

    /// Un show enregistré dans `concert.folie`, deux Rush patchées.
    fn saved_concert(dir: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
        let data = dir.join("donnees");
        let show_path = dir.join("concert.folie");
        let mut harness = harness(Storage::at(&data));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        assert!(harness.state_mut().save_to(&show_path));
        (data, show_path)
    }

    #[test]
    fn closing_without_changes_leaves_nothing_to_recover() {
        let dir = tempfile::tempdir().unwrap();
        let (data, show_path) = saved_concert(dir.path());

        let mut first = harness(Storage::at(&data));
        assert!(!first.state().windows.workspace.windows.is_empty(), "des fenêtres secondaires sont ouvertes");
        // Une modification recopiée, puis enregistrée : la copie de secours part avec.
        command(&mut first, "Fixture 1 Thru 2");
        command(&mut first, r#"Store Group 1 "Tout""#);
        first.state_mut().autosave_now();
        assert!(has_autosave(&data));
        first.get_by_label("Non enregistré").click();
        first.run_steps(2);
        assert!(!has_autosave(&data));

        close_main_window(&mut first);
        assert!(first.state().file.pending.is_none(), "rien à demander");
        assert!(first.query_by_label("Modifications non enregistrées").is_none());
        first.state_mut().file_exit();
        drop(first);

        let next = harness(Storage::at(&data));
        assert!(next.state().file.recovery.is_none(), "aucune question après une fermeture normale");
        assert_eq!(next.state().file.path.as_deref(), Some(show_path.as_path()));
        assert!(next.state().console.show.groups.contains_key(&1));

        // Un show neuf jamais touché se ferme aussi sans rien demander.
        let mut fresh = harness(Storage::disabled());
        close_main_window(&mut fresh);
        assert!(fresh.state().file.pending.is_none());
    }

    #[test]
    fn closing_with_changes_asks_first() {
        let dir = tempfile::tempdir().unwrap();
        let (data, show_path) = saved_concert(dir.path());

        let mut first = harness(Storage::at(&data));
        command(&mut first, "Fixture 1 Thru 2");
        command(&mut first, r#"Store Group 1 "Tout""#);
        first.state_mut().autosave_now();

        // Échap (comme un clic à côté) revient au show, sans rien perdre.
        close_main_window(&mut first);
        first.get_by_label("Modifications non enregistrées");
        first.key_press(egui::Key::Escape);
        first.run_steps(2);
        assert!(first.query_by_label("Modifications non enregistrées").is_none());
        assert!(first.state().file.dirty);
        assert!(!first.state().file.closing);
        assert!(has_autosave(&data), "la copie de secours reste tant qu'on n'a pas choisi");

        // Ne pas enregistrer : la copie de secours est effacée, même si l'arrêt passe ensuite par on_exit.
        close_main_window(&mut first);
        first.get_by_label("Ne pas enregistrer").click();
        first.run_steps(2);
        assert!(first.state().file.closing);
        first.state_mut().file_exit();
        assert!(!has_autosave(&data));
        drop(first);

        let mut next = harness(Storage::at(&data));
        assert!(next.state().file.recovery.is_none());
        assert!(next.state().console.show.groups.is_empty(), "la modification abandonnée n'est pas là");

        // Enregistrer : écrit dans concert.folie, puis ferme.
        command(&mut next, "Fixture 1 Thru 2");
        command(&mut next, r#"Store Group 2 "Face""#);
        close_main_window(&mut next);
        next.get_by_label("Enregistrer").click();
        next.run_steps(2);
        assert!(next.state().file.closing);
        assert!(!has_autosave(&data));
        drop(next);
        let reopened = folie_show::load(&show_path, &harness(Storage::disabled()).state().library).unwrap();
        assert!(reopened.show.groups.contains_key(&2));
    }

    #[test]
    fn quitting_from_the_dock_keeps_changes_for_next_launch() {
        // « Quitter » du Dock et la fermeture de session ne demandent rien : seul on_exit est appelé.
        let dir = tempfile::tempdir().unwrap();
        let (data, _) = saved_concert(dir.path());

        let mut first = harness(Storage::at(&data));
        command(&mut first, "Fixture 1 Thru 2");
        command(&mut first, r#"Store Group 1 "Tout""#);
        assert!(!has_autosave(&data), "pas encore recopiée");
        first.state_mut().file_exit();
        assert!(has_autosave(&data), "recopiée à l'arrêt : rien ne se perd");
        drop(first);

        let mut next = harness(Storage::at(&data));
        next.get_by_label("Récupérer").click();
        settle(&mut next);
        assert!(next.state().console.show.groups.contains_key(&1));
    }

    #[test]
    fn recovered_show_is_complete_and_keeps_its_path() {
        let dir = tempfile::tempdir().unwrap();
        let (data, show_path) = saved_concert(dir.path());

        let mut first = harness(Storage::at(&data));
        command(&mut first, "Fixture 1 Thru 2");
        command(&mut first, r#"Store Group 1 "Tout""#);
        command(&mut first, "ClearAll");
        command(&mut first, "Fixture 1 At 100");
        command(&mut first, r#"Store Cue 1 Fade 0 "Face""#);
        command(&mut first, "ClearAll");
        command(&mut first, "Fixture 2 At 30");
        command(&mut first, r#"Store Preset 1.1 "Demi""#);
        command(&mut first, "ClearAll");
        let expected = first.state().console.show.clone();
        assert!(!expected.groups.is_empty() && !expected.presets.is_empty());
        assert!(!expected.sequences.is_empty() && !expected.executors.is_empty());
        first.state_mut().autosave_now();
        drop(first); // plantage

        let mut second = harness(Storage::at(&data));
        second.get_by_label("Session non enregistrée");
        second.get_by_label("Folie-DMX s'est fermé sans enregistrer des modifications de « concert.folie ».");
        second.get_by_label("Récupérer").click();
        settle(&mut second);
        assert!(second.query_by_label("Session non enregistrée").is_none());
        let app = second.state();
        assert_eq!(app.console.show, expected, "patch, groupes, presets, cues et executors");
        assert_eq!(app.file.path.as_deref(), Some(show_path.as_path()), "le show d'origine");
        assert!(app.file.dirty, "reste à enregistrer");
        second.get_by_label("Non enregistré");

        // Fermer sans choisir : on demande, la copie reste.
        close_main_window(&mut second);
        assert_eq!(second.state().file.pending, Some(file::Pending::Quit));
        second.get_by_label("Enregistrer").click();
        second.run_steps(2);
        assert!(!has_autosave(&data));
        drop(second);

        let third = harness(Storage::at(&data));
        assert!(third.state().file.recovery.is_none(), "la question ne revient plus");
        assert_eq!(third.state().console.show, expected);
    }

    #[test]
    fn ignoring_the_recovery_reopens_the_saved_show() {
        let dir = tempfile::tempdir().unwrap();
        let (data, show_path) = saved_concert(dir.path());

        let mut first = harness(Storage::at(&data));
        command(&mut first, "Fixture 1 Thru 2");
        command(&mut first, r#"Store Group 1 "Tout""#);
        first.state_mut().autosave_now();
        drop(first);

        let mut second = harness(Storage::at(&data));
        second.get_by_label("Ignorer les supprime définitivement.");
        second.get_by_label("Ignorer").click();
        settle(&mut second);
        assert!(second.query_by_label("Session non enregistrée").is_none());
        assert!(!has_autosave(&data), "la copie de secours est supprimée");
        let app = second.state();
        assert_eq!(app.file.path.as_deref(), Some(show_path.as_path()));
        assert_eq!(app.console.show.patch.fixtures().len(), 2, "le dernier show enregistré");
        assert!(app.console.show.groups.is_empty());
        assert!(!app.file.dirty);
        drop(second);

        let third = harness(Storage::at(&data));
        assert!(third.state().file.recovery.is_none());
    }

    #[test]
    fn the_recovery_question_cannot_be_dismissed_by_accident() {
        let dir = tempfile::tempdir().unwrap();
        let (data, _) = saved_concert(dir.path());
        let mut first = harness(Storage::at(&data));
        command(&mut first, "Fixture 1 Thru 2");
        command(&mut first, r#"Store Group 1 "Tout""#);
        first.state_mut().autosave_now();
        drop(first);
        let recovered = std::fs::read(Storage::at(&data).recovery().unwrap().path).unwrap();

        let mut second = harness(Storage::at(&data));
        // Échap, un clic à côté, ⌘N : la question reste posée.
        second.key_press(egui::Key::Escape);
        second.run_steps(2);
        let outside = egui::pos2(5.0, 600.0);
        second.event(egui::Event::PointerMoved(outside));
        for pressed in [true, false] {
            let button = egui::PointerButton::Primary;
            second.event(egui::Event::PointerButton { pos: outside, button, pressed, modifiers: egui::Modifiers::NONE });
        }
        second.run_steps(2);
        second.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::N);
        second.run_steps(2);
        second.get_by_label("Session non enregistrée");
        assert!(second.state().file.recovery.is_some());

        // Même 30 s plus tard, la copie à récupérer n'est pas écrasée par le show vide.
        second.state_mut().mark_dirty();
        second.state_mut().autosave_due();
        second.run_steps(2);
        assert_eq!(std::fs::read(Storage::at(&data).recovery().unwrap().path).unwrap(), recovered);

        // Quitter sans répondre : la question reviendra.
        second.state_mut().file.dirty = false;
        close_main_window(&mut second);
        second.state_mut().file_exit();
        assert!(has_autosave(&data));
        drop(second);
        let third = harness(Storage::at(&data));
        assert!(third.state().file.recovery.is_some());
    }

    #[test]
    fn autosave_is_written_only_for_real_changes() {
        let dir = tempfile::tempdir().unwrap();
        let (data, _) = saved_concert(dir.path());

        let mut harness = harness(Storage::at(&data));
        let written = |harness: &mut Harness<'_, FolieApp>| {
            harness.state_mut().autosave_due();
            harness.run_steps(2);
            has_autosave(&data)
        };
        assert!(!harness.state().file.dirty, "ouvrir un show ne le modifie pas");
        assert!(!written(&mut harness));

        // Programmer et fenêtres ne font pas partie du show.
        command(&mut harness, "Fixture 1 At 50");
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num1);
        harness.run_steps(2);
        assert!(!harness.state().file.dirty);
        assert!(!written(&mut harness));

        // Marqué modifié sans l'être (ou modification défaite) : rien à recopier.
        harness.state_mut().mark_dirty();
        assert!(!written(&mut harness));
        assert!(!harness.state().file.dirty, "plus rien à enregistrer");

        // Une vraie modification, elle, est recopiée.
        command(&mut harness, "Fixture 1 Thru 2");
        command(&mut harness, r#"Store Group 1 "Tout""#);
        assert!(written(&mut harness));
    }

    /// Tape une commande dans la ligne de commande et la valide.
    fn command(harness: &mut Harness<'_, FolieApp>, line: &str) {
        let input = harness.get_by_role_and_label(Role::TextInput, "Commande");
        input.focus();
        input.type_text(line);
        harness.run_steps(1);
        harness.key_press(egui::Key::Enter);
        settle(harness);
    }

    fn output(harness: &Harness<'_, FolieApp>, channel: u16) -> u8 {
        harness.state().snapshot.output[0].get(channel).unwrap()
    }

    #[test]
    fn command_line_groups_and_presets_pools() {
        let mut harness = harness(Storage::disabled());
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 4);
        harness.get_by_label("Aucune").click();
        harness.run_steps(2);

        command(&mut harness, "fi 1 th 2 at 50");
        assert_eq!((output(&harness, 2), output(&harness, 16), output(&harness, 30)), (128, 128, 0));
        assert_eq!(harness.state().command_line.input, "", "la ligne est vidée après exécution");
        harness.get_by_label("Dimmer à 50 % sur 2 cibles");

        // Erreur expliquée, sans rien casser.
        command(&mut harness, "Fixture 99");
        harness.get_by_label("Fixture 99 n'est pas patchée");

        command(&mut harness, r#"Store Group 1 "Face""#);
        assert!(harness.state().file.dirty);
        command(&mut harness, "ClearAll");
        assert!(harness.state().console.selection().is_empty());

        // Rappel du groupe depuis son pool.
        harness.get_by_label("1\nFace").click();
        settle(&mut harness);
        assert_eq!(harness.state().console.selection().len(), 2);

        // Clic droit sur la case : renommer (le nom actuel est déjà dans le champ).
        harness.get_by_label("1\nFace").click_secondary();
        harness.run_steps(2);
        let field = harness.get_by_role_and_label(Role::TextInput, "Nom");
        field.focus();
        field.type_text(" cour");
        harness.run_steps(1);
        harness.key_press(egui::Key::Enter);
        harness.run_steps(2);
        assert_eq!(harness.state().console.show.groups[&1].name, "Face cour");
        assert!(harness.state().file.dirty);

        // … et supprimer, puis recréer pour la suite du test.
        harness.get_by_label("1\nFace cour").click_secondary();
        harness.run_steps(2);
        harness.get_all_by_label("Supprimer").last().unwrap().click(); // celui du menu, pas du patch
        harness.run_steps(2);
        assert!(harness.state().console.show.groups.is_empty());
        command(&mut harness, r#"Store Group 1 "Face""#);

        // Preset de dimmer enregistré avec Store armé, puis rappelé d'un clic.
        // Le Patch, devant le pool de presets, est fermé (⌘1) pour ne pas recevoir les clics.
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num1);
        harness.run_steps(2);
        harness.get_by_label("Full").click();
        settle(&mut harness);
        harness.get_by_label("1 Dimmer").click();
        harness.get_all_by_label("Store").last().unwrap().click(); // celui de la fenêtre Presets
        harness.run_steps(2);
        harness.get_all(By::new().role(Role::Button).label("1")).last().unwrap().click(); // case 1 du pool de presets
        settle(&mut harness);
        let preset = &harness.state().console.show.presets[&(FeatureGroup::Dimmer, 1)];
        assert_eq!(preset.values.len(), 2);

        command(&mut harness, "ClearAll");
        assert_eq!(output(&harness, 2), 0);
        harness.get_by_label("1\nDimmer 1").click();
        settle(&mut harness);
        assert_eq!((output(&harness, 2), output(&harness, 16)), (255, 255));
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("pools.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        // Preset en éventail : Store armé, « En éventail », puis une case libre.
        command(&mut harness, "Fixture 1 Thru 2 At 0 Thru 100");
        harness.get_all_by_label("Store").last().unwrap().click();
        harness.run_steps(2);
        harness.get_by_label("En éventail").click();
        harness.run_steps(1);
        harness.get_all(By::new().role(Role::Button).label("2")).last().unwrap().click();
        settle(&mut harness);
        let preset = &harness.state().console.show.presets[&(FeatureGroup::Dimmer, 2)];
        assert_eq!(preset.fan.values().next().map(Vec::as_slice), Some([0.0, 100.0].as_slice()));
        assert!(harness.query_by_label("En éventail").is_none(), "Store désarmé, la case disparaît");
        // Réétalé sur la sélection faite dans l'autre sens.
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 2 Thru 1");
        harness.get_by_label("2\nDimmer 2 (éventail)").click();
        settle(&mut harness);
        assert_eq!((output(&harness, 2), output(&harness, 16)), (255, 0));
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("pools-fan.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
    }

    #[test]
    fn window_layouts_from_the_menu_and_shortcut() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = harness(Storage::at(dir.path()));

        harness.get_by_label("Fenêtres").click();
        harness.run_steps(2);
        harness.get_by_label("Enregistrer la disposition…").click();
        harness.run_steps(2);
        let name = harness.get_by_role_and_label(Role::TextInput, "Nom");
        name.focus();
        name.type_text("Programmation");
        harness.run_steps(1);
        harness.get_by_label("Enregistrer").click();
        harness.run_steps(2);
        assert_eq!(harness.state().windows.layouts[&1].name, "Programmation");

        // On ferme les groupes depuis le menu…
        harness.get_by_label("Fenêtres").click();
        harness.run_steps(2);
        // L'entrée du menu porte aussi son raccourci : « Groupes ⌘2 ».
        // (l'accueil a aussi un lien « Groupes », plus bas dans la fenêtre).
        let menu_entry = harness.get_all(By::new().role(Role::Button).label_contains("Groupes")).min_by(|a, b| a.rect().min.y.total_cmp(&b.rect().min.y));
        menu_entry.unwrap().click();
        harness.run_steps(2);
        assert!(!harness.state().windows.workspace.is_open(WindowKind::Groups));

        // Les raccourcis de fenêtre basculent : ⌘2 rouvre les Groupes, ⌘2 les referme.
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num2);
        harness.run_steps(2);
        assert!(harness.state().windows.workspace.is_open(WindowKind::Groups));
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num2);
        harness.run_steps(2);
        assert!(!harness.state().windows.workspace.is_open(WindowKind::Groups));

        // En AZERTY, la touche 4 donne « ' » : ⌘4 arrive comme une apostrophe, sur la touche physique 4.
        let azerty_4 = egui::Event::Key {
            key: egui::Key::Quote,
            physical_key: Some(egui::Key::Num4),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        let was_open = harness.state().windows.workspace.is_open(WindowKind::Output);
        harness.event(azerty_4.clone());
        harness.run_steps(2);
        assert_ne!(harness.state().windows.workspace.is_open(WindowKind::Output), was_open, "⌘4 en AZERTY");
        harness.event(azerty_4);
        harness.run_steps(2);
        assert_eq!(harness.state().windows.workspace.is_open(WindowKind::Output), was_open);

        // … et ⌥⌘1 (Ctrl Maj 1 hors Mac) les rouvre avec le reste de la disposition.
        harness.key_press_modifiers(windows::LAYOUT_MODIFIERS, egui::Key::Num1);
        harness.run_steps(2);
        assert!(harness.state().windows.workspace.is_open(WindowKind::Groups));
        harness.get_by_label("Disposition 1 « Programmation » rappelée");

        // Les dispositions survivent au redémarrage.
        drop(harness);
        let again = harness_restored(Storage::at(dir.path()));
        assert_eq!(again.state().windows.layouts[&1].name, "Programmation");
    }

    /// Comme `harness`, mais en gardant l'espace de travail et les dispositions enregistrés.
    fn harness_restored(storage: Storage) -> Harness<'static, FolieApp> {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1900.0, 900.0))
            .build_eframe(move |cc| FolieApp::new(cc, storage));
        harness.run_steps(2);
        harness
    }

    /// Deux enregistrements : deux copies de secours ; Fichier > Copies de secours rouvre
    /// la plus ancienne à la place du show, à enregistrer dans le show d'origine.
    #[test]
    fn reopen_a_backup_from_the_file_menu() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Concert.folie");
        let mut harness = harness(Storage::at(&dir.path().join("donnees")));
        command(&mut harness, "Tempo 100");
        assert!(harness.state_mut().save_to(&path));
        std::thread::sleep(Duration::from_millis(1100)); // une autre seconde, une autre copie
        command(&mut harness, "Tempo 140");
        assert!(harness.state_mut().save_to(&path));
        let backups = harness.state().file.storage.backups(&path);
        assert_eq!(backups.len(), 2);

        harness.get_by_label("Fichier").click();
        harness.run_steps(2);
        harness.get_by_label("Copies de secours").click();
        harness.run_steps(2);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("copies-de-secours.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label(&backups[1].label).click();
        settle(&mut harness);
        let app = harness.state();
        assert_eq!(app.console.show.tempo, 100.0, "la version d'avant");
        assert_eq!(app.file.path.as_deref(), Some(path.as_path()), "Enregistrer remplacera le show");
        assert!(app.file.dirty);
    }

    /// Glisser une case la déplace (ou l'échange), Option-glisser la copie ; le menu d'une
    /// case et celui d'un executor font de même avec un numéro.
    #[test]
    fn copy_and_move_pool_cells_and_executors() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        let window = |kind, x: f32, y: f32, w: f32, h: f32| WindowState {
            kind,
            placement: Placement::at_size(egui::pos2(x, y), egui::vec2(w, h)),
            preset_family: None,
        };
        workspace.windows.push(window(WindowKind::Groups, 1560.0, 40.0, 760.0, 330.0));
        workspace.windows.push(window(WindowKind::Macros, 1560.0, 420.0, 760.0, 330.0));
        workspace.windows.push(window(WindowKind::Executors, 40.0, 900.0, 1500.0, 700.0));
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2400.0, 1700.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        // Le Patch fermé : il ne cache plus rien.
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num1);
        harness.run_steps(2);
        command(&mut harness, "Fixture 1");
        command(&mut harness, r#"Store Group 1 "Jardin""#);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 2");
        command(&mut harness, r#"Store Group 2 "Cour""#);
        command(&mut harness, "ClearAll");
        command(&mut harness, r#"Store Macro 1 "Ballet""#);
        command(&mut harness, "Fixture 1 At 100");
        command(&mut harness, r#"Store Executor 3"#);
        command(&mut harness, "ClearAll");
        settle(&mut harness);

        let drag = |h: &mut Harness<'_, FolieApp>, from: egui::Pos2, to: egui::Pos2, modifiers: egui::Modifiers| {
            let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers };
            h.hover_at(from);
            h.run_steps(1);
            h.event_modifiers(button(from, true), modifiers);
            h.run_steps(1);
            for step in 1..=6 {
                h.event_modifiers(egui::Event::PointerMoved(from.lerp(to, step as f32 / 6.0)), modifiers);
                h.run_steps(1);
            }
            h.event_modifiers(button(to, false), modifiers);
            h.run_steps(2);
        };
        let groups = |h: &Harness<'_, FolieApp>| -> Vec<(u32, String)> {
            h.state().console.show.groups.iter().map(|(n, g)| (*n, g.name.clone())).collect()
        };

        // Glisser « Jardin » sur « Cour » : les deux s'échangent.
        let (jardin, cour) = (harness.get_by_label("1\nJardin").rect().center(), harness.get_by_label("2\nCour").rect().center());
        drag(&mut harness, jardin, cour, egui::Modifiers::NONE);
        assert_eq!(groups(&harness), [(1, "Cour".into()), (2, "Jardin".into())]);
        // Option-glisser vers une case libre (la 4, à droite de la 2) : une copie.
        let step = cour.x - jardin.x;
        let free = cour + egui::vec2(2.0 * step, 0.0);
        drag(&mut harness, cour, free, egui::Modifiers::ALT);
        assert_eq!(groups(&harness), [(1, "Cour".into()), (2, "Jardin".into()), (4, "Jardin".into())]);

        // Clic droit sur « Cour » : la fixture 1 s'y ajoute.
        command(&mut harness, "Fixture 1");
        harness.get_by_label("1\nCour").click_secondary();
        harness.run_steps(2);
        harness.get_by_label("Ajouter la sélection").click();
        settle(&mut harness);
        assert_eq!(harness.state().console.show.groups[&1].targets.len(), 2);
        command(&mut harness, "ClearAll");

        // Menu d'une macro : « Vers la case ».
        harness.get_by_label("1\nBallet").click_secondary();
        harness.run_steps(2);
        let field = harness.get_by_role_and_label(Role::TextInput, "Vers la case");
        field.focus();
        field.type_text("5");
        harness.run_steps(2);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("case-copier-vers.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("Déplacer").click();
        settle(&mut harness);
        assert_eq!(harness.state().console.show.macros.keys().copied().collect::<Vec<_>>(), [5]);

        // Executor 3 glissé par son numéro sur la place 6.
        let sequence = harness.state().console.show.executors[&3].sequence;
        harness.state_mut().console.rename_executor(3, "Face".into()).unwrap();
        command(&mut harness, "Fixture 2 At 100");
        command(&mut harness, "Store Executor 4");
        command(&mut harness, "ClearAll");
        harness.state_mut().console.rename_executor(4, "Contre".into()).unwrap();
        settle(&mut harness);
        // Le numéro est juste à gauche du nom ; les cartes sont à intervalles réguliers.
        // Le nom est aussi dans l'en-tête de la fenêtre (executor sélectionné) : celui de la carte est plus bas.
        let on_card = |h: &Harness<'_, FolieApp>, label: &str| {
            h.get_all_by_label(label).map(|n| n.rect()).max_by(|a, b| a.top().total_cmp(&b.top())).unwrap()
        };
        let name = on_card(&harness, "Face");
        let from = egui::pos2(name.left() - 16.0, name.center().y);
        // Écart entre deux cartes : du nom de l'executor 3 à celui du 4.
        let spacing = on_card(&harness, "Contre").left() - name.left();
        let to = from + egui::vec2(3.0 * spacing, 80.0);
        drag(&mut harness, from, to, egui::Modifiers::NONE);
        let executors = &harness.state().console.show.executors;
        assert!(!executors.contains_key(&3));
        assert_eq!(executors[&6].sequence, sequence);
        harness.get_by_label("Executor 3 déplacé en 6");

        // Menu de l'executor : copie vers la place 8, avec sa propre séquence.
        let six = egui::pos2(to.x, from.y);
        harness.hover_at(six);
        harness.run_steps(1);
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton { pos: six, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE });
        }
        harness.run_steps(2);
        let field = harness.get_by_role_and_label(Role::TextInput, "Vers l'executor");
        field.focus();
        field.type_text("8");
        harness.run_steps(2);
        harness.get_by_label("Copier").click();
        settle(&mut harness);
        let executors = &harness.state().console.show.executors;
        assert!(executors.contains_key(&8));
        assert_ne!(executors[&8].sequence, executors[&6].sequence);
    }

    /// Fenêtre Vidéos : choix de l'écran du projecteur, mire, puis un clip dans la sortie et
    /// l'aperçu ; Tout arrêter remet au noir.
    #[test]
    fn video_output_on_the_chosen_screen() {
        use crate::screens::Display;
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Videos,
            placement: Placement::at_size(egui::pos2(200.0, 40.0), egui::vec2(1180.0, 480.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(1400.0, 900.0));
        let screen = |name: &str, x: f32, primary: bool| Display {
            name: name.into(),
            rect: egui::Rect::from_min_size(egui::pos2(x, 0.0), egui::vec2(1920.0, 1080.0)),
            pixels: (1920, 1080),
            primary,
        };
        harness.state_mut().video.set_displays(vec![screen("Écran intégré", 0.0, true), screen("Epson EB-W", 1920.0, false)]);
        settle(&mut harness);
        harness.get_by_label("Pas de sortie : choisissez l'écran du vidéoprojecteur.");
        assert!(harness.query_by_label("Sortie vidéo").is_none());

        harness.get_by_role_and_label(Role::ComboBox, "Écran").click();
        settle(&mut harness);
        harness.get_by_label("Epson EB-W — 1920 × 1080").click();
        settle(&mut harness);
        assert_eq!(harness.state().video.display, "Epson EB-W");
        harness.get_by_label("Sortie en plein écran ; Échap sur la sortie la coupe.");
        harness.get_by_label("Sortie vidéo");

        harness.get_by_label("Mire").click();
        settle(&mut harness);
        assert!(harness.state().video.pattern);
        harness.get_by_label("Aperçu : la mire");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            harness.render().expect("rendu").save(std::path::Path::new(&dir).join("video-mire.png")).expect("écriture de l'image");
        }
        harness.get_by_label("Mire").click();
        settle(&mut harness);

        let Some(ffmpeg) = folie_video::tools::tool("ffmpeg") else {
            eprintln!("FFmpeg absent : fin du test vidéo sautée");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mire.mp4");
        let made = folie_video::tools::command(&ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=640x360:rate=25:duration=5"])
            .args(["-c:v", "libx264"])
            .args(["-pix_fmt", "yuv420p"])
            .arg(&path)
            .status()
            .unwrap()
            .success();
        assert!(made);
        harness.state_mut().import_videos(std::slice::from_ref(&path));
        let mut ready = false;
        for _ in 0..100 {
            settle(&mut harness);
            if harness.query_by_label_contains("640 × 360, 25.00 im/s, h264, 0:05.0, sans son").is_some() {
                ready = true;
                break;
            }
        }
        assert!(ready, "infos du clip lues");
        assert!(harness.state().file.dirty, "le pool fait partie du show");
        harness.get_by_label("Lancer").click();
        for _ in 0..100 {
            settle(&mut harness);
            if harness.state().video.showing() {
                break;
            }
        }
        settle(&mut harness);
        harness.get_by_label("Aperçu de la sortie");
        harness.get_by_label("Relancer");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            harness.render().expect("rendu").save(std::path::Path::new(&dir).join("video-sortie.png")).expect("écriture de l'image");
        }
        harness.get_by_label("Tout arrêter").click();
        settle(&mut harness);
        assert!(!harness.state().video.showing());
        harness.get_by_label("Aperçu : noir, aucun clip en cours");

        // Un marqueur à 0,3 s éteint le clip.
        let marker = folie_show::media::Marker { time: 0.3, name: "Fin".into(), command: "Video 1 Off".into() };
        harness.state_mut().console.show.videos.get_mut(&1).unwrap().markers.push(marker);
        command(&mut harness, "Video 1");
        let mut seen = false;
        for _ in 0..200 {
            settle(&mut harness);
            seen |= harness.state().video.showing();
            if seen && !harness.state().video.showing() {
                break;
            }
        }
        assert!(seen && !harness.state().video.showing(), "lancé puis éteint par son marqueur");
        harness.get_by_label("Aperçu : noir, aucun clip en cours");

        // Une photo : tenue jusqu'à l'arrêt, sans entrée, boucle, volume ni marqueurs.
        let photo = dir.path().join("affiche.png");
        let made = folie_video::tools::command(&ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=size=480x640", "-frames:v", "1"])
            .arg(&photo)
            .status()
            .unwrap()
            .success();
        assert!(made);
        let number = harness.state_mut().import_videos(std::slice::from_ref(&photo)).unwrap();
        harness.state_mut().video.selected = Some(number);
        let mut ready = false;
        for _ in 0..100 {
            settle(&mut harness);
            if harness.query_by_label_contains("Photo, 480 × 640, png").is_some() {
                ready = true;
                break;
            }
        }
        assert!(ready, "photo lue");
        harness.get_by_label("Durée");
        assert!(harness.query_by_label("Boucle").is_none() && harness.query_by_label("Marqueurs").is_none());
        harness.get_by_label("Lancer").click();
        for _ in 0..100 {
            settle(&mut harness);
            if harness.state().video.showing() {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        settle(&mut harness);
        assert!(harness.state().video.showing(), "la photo reste");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            harness.render().expect("rendu").save(std::path::Path::new(&dir).join("video-photo.png")).expect("écriture de l'image");
        }
        command(&mut harness, &format!("Video {number} Off"));
        settle(&mut harness);
        assert!(!harness.state().video.showing());
    }

    /// La case « Cue only » de la fenêtre Cues : Store Cue protège la cue suivante.
    #[test]
    fn cue_only_checkbox_protects_the_next_cue() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Cues,
            placement: Placement::at_size(egui::pos2(1520.0, 40.0), egui::vec2(700.0, 560.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2300.0, 1200.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        for (cue, line) in [(1, "Fixture 1 At 100"), (2, "Fixture 2 At 100")] {
            command(&mut harness, "ClearAll");
            command(&mut harness, line);
            command(&mut harness, &format!("Store Cue {cue}"));
        }
        command(&mut harness, "ClearAll");
        harness.get_by_label("Cue only").click();
        harness.run_steps(2);
        assert!(harness.state().console.cue_only);
        command(&mut harness, "Fixture 1 At 50");
        command(&mut harness, "Store Cue 1");
        harness.get_by_label("Cue 1 complétée sur l'executor 1 (fondu 2 s) ; cue only : 1 valeur écrite dans la cue suivante pour qu'elle ne change pas");
        let cue2 = &harness.state().console.show.sequences[&1].cues[&folie_show::CueNumber::whole(2)];
        assert!(cue2.values.contains_key(&FixtureId(1)), "la cue 2 garde la fixture 1 à 100");
    }

    /// Clic droit sur une cue : « Vers la cue », Copier puis Déplacer ; la cue suivante
    /// garde son aspect.
    #[test]
    fn copy_and_move_from_the_cue_menu() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Cues,
            placement: Placement::at_size(egui::pos2(1520.0, 40.0), egui::vec2(700.0, 560.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2300.0, 1200.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        for (cue, line, name) in [(1, "Fixture 1 At 100", "Face"), (2, "Fixture 2 At 100", "Contre")] {
            command(&mut harness, "ClearAll");
            command(&mut harness, line);
            command(&mut harness, &format!(r#"Store Cue {cue} "{name}""#));
        }
        command(&mut harness, "ClearAll");
        let numbers = |h: &Harness<'_, FolieApp>| -> Vec<String> { h.state().console.show.sequences[&1].cues.keys().map(|n| n.to_string()).collect() };

        harness.get_by_label("Contre").click_secondary();
        harness.run_steps(2);
        let field = harness.get_by_role_and_label(Role::TextInput, "Vers la cue");
        field.focus();
        field.type_text("0.5");
        harness.run_steps(2);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("cue-copier-vers.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("Copier").click();
        settle(&mut harness);
        assert_eq!(numbers(&harness), ["0.5", "1", "2"]);
        harness.get_by_label("Cue 2 copiée en 0.5 ; 1 valeur écrite pour garder l'aspect des cues suivantes");
        // La cue 1 garde son aspect : la fixture 2 y est remise à 0 en dur.
        let cue1 = &harness.state().console.show.sequences[&1].cues[&folie_show::CueNumber::whole(1)];
        assert!(cue1.values.contains_key(&FixtureId(2)));

        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);
        harness.get_all_by_label("Contre").next().unwrap().click_secondary();
        harness.run_steps(2);
        let field = harness.get_by_role_and_label(Role::TextInput, "Vers la cue");
        field.focus();
        field.type_text("3");
        harness.run_steps(2);
        harness.get_by_label("Déplacer").click();
        settle(&mut harness);
        assert_eq!(numbers(&harness), ["1", "2", "3"], "la 0.5 est devenue la 3");
    }

    /// Touche H et bouton HIGHLIGHT : la sélection à fond ; flèche droite : la fixture
    /// suivante seule ; un clic sur le bouton éteint.
    #[test]
    fn highlight_key_and_button() {
        let mut harness = harness(Storage::disabled());
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        command(&mut harness, "Fixture 1 Thru 2 At 10");
        let blank = egui::pos2(300.0, 900.0);
        harness.hover_at(blank);
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton { pos: blank, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        }
        harness.run_steps(2);
        harness.key_press(egui::Key::H);
        settle(&mut harness);
        assert!(harness.state().console.highlight());
        assert_eq!((output(&harness, 2), output(&harness, 16)), (255, 255));
        harness.key_press(egui::Key::ArrowRight);
        settle(&mut harness);
        assert_eq!(harness.state().console.selection(), [Target::whole(FixtureId(1))]);
        assert_eq!((output(&harness, 2), output(&harness, 16)), (255, 25), "la 2 revient à ses 10 %");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("highlight.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("HIGHLIGHT").click();
        settle(&mut harness);
        assert!(!harness.state().console.highlight());
        assert_eq!(output(&harness, 2), 25);
    }

    /// Cmd-Z hors de la ligne de commande : Oops. Un réglage fait dans la fenêtre Cues
    /// s'annule d'abord, puis le Store ; le Go, lui, reste joué.
    #[test]
    fn oops_with_command_z() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Cues,
            placement: Placement::at_size(egui::pos2(1520.0, 40.0), egui::vec2(640.0, 380.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2300.0, 1200.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 1);
        command(&mut harness, "Fixture 1 At 100");
        command(&mut harness, "Store Cue 1 Fade 0");
        command(&mut harness, "ClearAll");
        command(&mut harness, "Go");
        let described = |text: &'static str| By::new().predicate(move |n| n.description().as_deref() == Some(text));
        harness.get(described("Fondu de la cue 1")).set_value_accesskit(3.0);
        settle(&mut harness);
        let cues = |h: &Harness<'_, FolieApp>| h.state().console.show.sequences.get(&1).map_or(0, |s| s.cues.len());
        let fade = |h: &Harness<'_, FolieApp>| h.state().console.show.sequences[&1].cues[&folie_show::CueNumber::whole(1)].fade;
        assert_eq!(fade(&harness), 3.0);

        // Le focus quitte la ligne de commande (clic dans le vide), puis Cmd-Z.
        let blank = egui::pos2(300.0, 900.0);
        harness.hover_at(blank);
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton { pos: blank, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        }
        harness.run_steps(2);
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        settle(&mut harness);
        assert_eq!(fade(&harness), 0.0, "fondu remis");
        let feedback = harness.state().command_line.feedback.clone().unwrap().1;
        assert!(feedback.starts_with("Oops : dernière modification annulée (encore "), "{feedback}");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("oops.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        settle(&mut harness);
        assert_eq!(harness.state().console.programmer().len(), 1, "ClearAll annulé : le programmer revient");
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        settle(&mut harness);
        assert_eq!(cues(&harness), 0, "Store annulé");
        assert_eq!(harness.state().snapshot.executors.get(&1), None, "plus de séquence à jouer");
    }

    /// Fader GM de la barre du haut : il baisse le dimmer, passe en ambre, est gardé dans
    /// les réglages et retrouvé au lancement suivant ; double-clic : 100 %.
    #[test]
    fn grand_master_in_the_top_bar() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = harness(Storage::at(dir.path()));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 1);
        command(&mut harness, "Fixture 1 At 100");
        assert_eq!(output(&harness, 2), 255);
        harness.get_by_role_and_label(Role::Slider, "GM").set_value_accesskit(40.0);
        settle(&mut harness);
        assert_eq!(output(&harness, 2), 102, "40 % de 255");
        harness.get_by_label("40 %");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("grand-master.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        // Posé depuis plus d'une seconde : enregistré.
        std::thread::sleep(Duration::from_millis(1100));
        harness.run_steps(2);
        assert_eq!(Storage::at(dir.path()).grand_master(), 0.4);
        drop(harness);
        let mut harness = self::harness(Storage::at(dir.path()));
        settle(&mut harness);
        assert_eq!(harness.state().snapshot.grand_master, 0.4, "retrouvé au lancement");
        // Les deux clics dans la même image (le harnais espace sinon ses événements de 0,25 s).
        let at = harness.get_by_role_and_label(Role::Slider, "GM").rect().center();
        harness.hover_at(at);
        harness.run_steps(1);
        for pressed in [true, false, true, false] {
            let click = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            harness.input_mut().events.push(click);
        }
        settle(&mut harness);
        assert_eq!(harness.state().snapshot.grand_master, 1.0, "double-clic : 100 %");
    }

    /// Colonne « départ » de la fenêtre Cues : cue 2 en Follow, cue 3 en Wait, puis Go :
    /// la 2 suit, la 3 s'annonce par un compte à rebours dans la liste et sur l'executor.
    #[test]
    fn cues_follow_and_wait() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        let window = |kind, x: f32, y: f32, w: f32, h: f32| WindowState {
            kind,
            placement: Placement::at_size(egui::pos2(x, y), egui::vec2(w, h)),
            preset_family: None,
        };
        workspace.windows.push(window(WindowKind::Cues, 1520.0, 40.0, 640.0, 380.0));
        workspace.windows.push(window(WindowKind::Executors, 900.0, 820.0, 1350.0, 700.0));
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2300.0, 1600.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 1);
        for (cue, level, name) in [(1, 30, "Lever"), (2, 60, "Plein"), (3, 100, "Final")] {
            command(&mut harness, &format!("Fixture 1 At {level}"));
            command(&mut harness, &format!(r#"Store Cue {cue} Fade 0 "{name}""#));
        }
        command(&mut harness, "ClearAll");
        let described = |text: String| By::new().predicate(move |n| n.description().is_some_and(|d| d.starts_with(&text)));
        let cue = |h: &Harness<'_, FolieApp>, n: u32| h.state().console.show.sequences[&1].cues[&folie_show::CueNumber::whole(n)].clone();

        // Cue 2 : Follow, depuis le menu de sa colonne « départ ».
        harness.get(described("Départ de la cue 2 :".into())).click();
        harness.run_steps(2);
        harness.get_by_label("Follow : à la fin de la précédente").click();
        settle(&mut harness);
        assert_eq!(cue(&harness, 2).trigger, folie_show::CueTrigger::Follow);
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);
        // Cue 3 : Wait, puis 5 s.
        harness.get(described("Départ de la cue 3 :".into())).click();
        harness.run_steps(2);
        harness.get_by_label("Wait :").click();
        harness.run_steps(2);
        assert_eq!(cue(&harness, 3).trigger, folie_show::CueTrigger::Wait(2.0), "2 s proposées d'abord");
        harness.get(described("Secondes après le départ".into())).set_value_accesskit(5.0);
        settle(&mut harness);
        assert_eq!(cue(&harness, 3).trigger, folie_show::CueTrigger::Wait(5.0));
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("cues-depart-menu.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);
        harness.get_by_label("Follow");
        harness.get_by_label("Wait 5 s");

        // Go : la cue 2 suit tout de suite, la 3 attend ses 5 s, compte à rebours affiché.
        harness.get_all(By::new().role(Role::Button).label("Go")).find(|n| n.rect().min.y > 800.0).unwrap().click();
        settle(&mut harness);
        assert_eq!(harness.state().snapshot.executors[&1].cue, Some(1), "Follow");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("cues-follow-wait.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        let countdown = |h: &Harness<'_, FolieApp>| {
            h.query_all(By::new().predicate(|n| {
                let text = n.label().or_else(|| n.value()).unwrap_or_default();
                text.starts_with("DANS ") && text.ends_with(" S")
            }))
            .count()
        };
        assert_eq!(countdown(&harness), 1, "la cue 3 annonce son départ");
        harness.get_by_label("› 3 Final");
        assert_eq!(harness.state().snapshot.executors[&1].auto_next.map(|(n, _)| n), Some(2));
    }

    #[test]
    fn cues_and_executors_windows() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        let window = |kind, x: f32, y: f32, w: f32, h: f32| WindowState {
            kind,
            placement: Placement::at_size(egui::pos2(x, y), egui::vec2(w, h)),
            preset_family: None,
        };
        workspace.windows.push(window(WindowKind::Cues, 1520.0, 40.0, 560.0, 380.0));
        workspace.windows.push(window(WindowKind::Executors, 900.0, 820.0, 1350.0, 700.0));
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2300.0, 1600.0));
        harness.get_by_label("Aucune cue. Réglez des valeurs puis tapez « Store Cue », ou :");

        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 1 At 100");
        command(&mut harness, r#"Store Cue 1 Fade 0 "Face""#);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 2 At 100");
        command(&mut harness, r#"Store Cue Fade 0 "Contre""#);
        command(&mut harness, "ClearAll");
        assert!(harness.state().file.dirty, "les cues sont à enregistrer dans le show");
        assert_eq!(output(&harness, 2), 0);

        // Bouton Go de l'executor 1 (« Go » est aussi le départ des cues, dans la fenêtre Cues).
        let go = |h: &Harness<'_, FolieApp>| {
            h.get_all(By::new().role(Role::Button).label("Go")).find(|n| n.rect().min.y > 800.0).unwrap().click()
        };
        go(&harness);
        settle(&mut harness);
        assert_eq!((output(&harness, 2), output(&harness, 16)), (255, 0));
        harness.get_by_label("1 Face"); // cue en cours affichée dans les executors
        harness.get_by_label("› 2 Contre");
        go(&harness);
        settle(&mut harness);
        assert_eq!((output(&harness, 2), output(&harness, 16)), (255, 255));
        harness.get_all(By::new().role(Role::Button).label("Back")).next().unwrap().click();
        settle(&mut harness);
        assert_eq!(output(&harness, 16), 0);

        // Store armé, puis « Enregistrer ici » sur l'executor 2, encore vide.
        command(&mut harness, "Fixture 2 At 100");
        harness.get_by_label("STORE").click(); // celui de la barre du haut
        harness.run_steps(2);
        harness.get_all_by_label("Enregistrer ici").nth(1).unwrap().click();
        settle(&mut harness);
        assert!(!harness.state().store_armed, "Store se désarme après usage");
        assert_eq!(harness.state().console.show.executors[&2].sequence, 2);
        harness.get_by_label("Cue 1 enregistrée sur l'executor 2 (fondu 2 s)");

        // Clic droit sur le numéro de l'executor 1 : options.
        harness.get_all(By::new().role(Role::Button).label("1")).find(|n| n.rect().min.y > 800.0).unwrap().click_secondary();
        harness.run_steps(2);
        harness.get_by_label("Boucler en fin de séquence").click();
        harness.run_steps(2);
        assert!(harness.state().console.show.executors[&1].options.wrap);
        harness.get_by_label("Go · boucle"); // mode et options sur la carte
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("executor-menu.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        // Couleur de repère : une pastille de la palette, puis plus de couleur.
        harness.get_by_label("Couleur").click();
        harness.run_steps(2);
        // Les pastilles du menu (20 points), pas les couleurs rapides du Programmer.
        let swatch = |h: &Harness<'_, FolieApp>, name: &str| {
            h.get_all_by_label(name).find(|n| (n.rect().width() - 20.0).abs() < 0.5).expect("pastille").click();
        };
        swatch(&harness, "Vert");
        harness.run_steps(2);
        assert_eq!(harness.state().console.show.executors[&1].options.color, Some([76, 175, 80]));
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("executor-couleur.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("executor-carte-couleur.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_all(By::new().role(Role::Button).label("1")).find(|n| n.rect().min.y > 800.0).unwrap().click_secondary();
        harness.run_steps(2);
        harness.get_by_label("Couleur").click();
        harness.run_steps(2);
        harness.get_by_label("Aucune").click();
        harness.run_steps(2);
        assert_eq!(harness.state().console.show.executors[&1].options.color, None);
        swatch(&harness, "Rouge");
        harness.run_steps(2);
        assert_eq!(harness.state().console.show.executors[&1].options.color, Some([229, 72, 77]));

        // Fenêtre Cues, sur la séquence de l'executor 1 : cue 1 en cours après le Back.
        harness.key_press(egui::Key::Escape);
        harness.state_mut().console.select_executor(1);
        settle(&mut harness);
        // Les numéros de cue, à distinguer de ceux du patch et des executors.
        let in_cues = |r: egui::Rect| r.min.x > 1520.0 && r.max.y < 420.0;
        let cue_number = |h: &Harness<'_, FolieApp>, label: &str| {
            h.get_all(By::new().role(Role::Button).label(label)).find(|n| in_cues(n.rect())).unwrap().rect()
        };
        harness.get_by_label("EN COURS");
        harness.get_by_label("SUIVANTE");
        assert_eq!(harness.get_all_by_label("1 fixture").count(), 2, "contenu de chaque cue");
        assert!(cue_number(&harness, "2").min.y > cue_number(&harness, "1").min.y);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("cues.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        // Clic sur un numéro : Goto.
        harness.get_all(By::new().role(Role::Button).label("2")).find(|n| in_cues(n.rect())).unwrap().click();
        settle(&mut harness);
        assert_eq!(output(&harness, 16), 255, "Goto cue 2");

        // Fondu et délai réglés depuis la liste. Ces champs sont nommés par leur valeur :
        // on les retrouve par leur infobulle, qui est leur description.
        let described = |text: &'static str| By::new().predicate(move |n| n.description().as_deref() == Some(text));
        harness.get(described("Fondu de la cue 2")).set_value_accesskit(1.5);
        settle(&mut harness);
        harness.get(described("Délai de la cue 2")).set_value_accesskit(0.5);
        settle(&mut harness);
        let cue = |h: &Harness<'_, FolieApp>, n: u32| h.state().console.show.sequences[&1].cues[&folie_show::CueNumber::whole(n)].clone();
        assert_eq!((cue(&harness, 2).fade, cue(&harness, 2).delay), (1.5, 0.5));

        // Clic droit sur la ligne : renommer.
        harness.get_by_label("Contre").click_secondary();
        harness.run_steps(2);
        harness.get_by_role_and_label(Role::TextInput, "Nom").type_text(" bis");
        harness.run_steps(1);
        harness.get_by_label("Renommer").click();
        settle(&mut harness);
        assert_eq!(cue(&harness, 2).name, "Contre bis");

        // Clic droit, temps par famille : le Dimmer de la cue 2 en 3 s, affiché sur la ligne.
        harness.get_by_label("Contre bis").click_secondary();
        harness.run_steps(2);
        harness.get(described("Fondu de Dimmer, cue 2")).set_value_accesskit(3.0);
        harness.run_steps(2);
        assert_eq!(cue(&harness, 2).family_times[&folie_fixture::FeatureGroup::Dimmer].fade, Some(3.0));
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("cues-family-times.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);
        harness.get_by_label("Dimmer 3 s +0.5"); // le délai reste celui de la cue

        // Bloquer, puis débloquer, depuis le même menu.
        harness.get_by_label("Contre bis").click_secondary();
        harness.run_steps(2);
        harness.get_by_label("Bloquer").click();
        harness.run_steps(2);
        assert!(cue(&harness, 2).values.contains_key(&folie_fixture::FixtureId(1)), "la cue 2 tient la fixture 1 en dur");
        harness.get_by_label("Débloquer").click();
        harness.run_steps(2);
        assert!(!cue(&harness, 2).values.contains_key(&folie_fixture::FixtureId(1)));
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);

        // Touche S : arme Store, la rappuyer le désarme.
        harness.key_press(egui::Key::S);
        harness.run_steps(2);
        assert!(harness.state().store_armed, "S arme Store");
        harness.key_press(egui::Key::S);
        harness.run_steps(2);
        assert!(!harness.state().store_armed, "S le désarme");

        // Store armé : les numéros de cue complètent la cue avec le programmer.
        // Pendant la saisie d'une commande, S est une lettre comme une autre.
        harness.get_by_role_and_label(Role::TextInput, "Commande").focus();
        harness.run_steps(1);
        harness.key_press(egui::Key::S);
        harness.run_steps(2);
        assert!(!harness.state().store_armed, "S tapé dans la ligne de commande n'arme pas Store");
        command(&mut harness, "Fixture 2 At 50");
        harness.key_press(egui::Key::Escape); // quitte la ligne de commande
        harness.run_steps(2);
        harness.key_press(egui::Key::S);
        harness.run_steps(2);
        harness.get_by_label("Store armé : cliquez un numéro pour compléter cette cue");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("cues-store.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_all(By::new().role(Role::Button).label("1")).find(|n| in_cues(n.rect())).unwrap().click();
        settle(&mut harness);
        assert!(!harness.state().store_armed, "Store se désarme après usage");
        assert_eq!(cue(&harness, 1).values.len(), 2, "la cue 1 tient maintenant les deux fixtures");
        harness.get_by_label("2 fixtures");
        command(&mut harness, "ClearAll");

        // Suppression.
        harness.get(described("Supprimer la cue 2")).click();
        settle(&mut harness);
        assert!(!harness.state().console.show.sequences[&1].cues.contains_key(&folie_show::CueNumber::whole(2)));
        harness.get_by_label("1 cue");
    }

    /// Effet à pas, comme un phaser de grandMA3 : un modèle, un preset, les valeurs du programmer.
    #[test]
    fn step_effects_between_presets() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Effects,
            placement: Placement::at_size(egui::pos2(1520.0, 40.0), egui::vec2(620.0, 700.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2200.0, 1000.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 4);
        command(&mut harness, r#"Fixture 1 Thru 4 Attribute "Red" At 100"#);
        command(&mut harness, r#"Store Preset 4.1 "Rouge""#);

        harness.get_by_label("8 Pas couleurs").click();
        settle(&mut harness);
        let steps = |h: &Harness<'_, FolieApp>| h.state().console.programmer_effects()[0].steps.clone();
        assert_eq!(steps(&harness).len(), 3);
        assert_eq!(harness.state().snapshot.running_effects, 1);
        harness.get_by_label("1 couleur");

        harness.get_by_label("+ Preset").click();
        harness.run_steps(2);
        harness.get_by_label("Couleur").hover();
        harness.run_steps(2);
        harness.get_by_label("1 Rouge").click();
        settle(&mut harness);
        assert_eq!(steps(&harness)[3], folie_show::Step::Preset(folie_fixture::FeatureGroup::Color, 1));
        harness.get_by_label("4 Rouge");

        harness.get_by_label("+ Programmer").click();
        settle(&mut harness);
        let folie_show::Step::Values(values) = &steps(&harness)[4] else { panic!("pas de valeurs") };
        assert!(values.contains(&(folie_fixture::Attribute::ColorMix("Red".into()), 100.0)), "{values:?}");
        harness.get_by_label("Pas 5 de « Pas couleurs » : les valeurs du programmer");

        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("effects-steps.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        // Menu d'un pas : le Rouge avance d'une place, puis le premier pas est retiré.
        harness.get_by_label("4 Rouge").click();
        harness.run_steps(2);
        harness.get_by_label("Avancer").click();
        settle(&mut harness);
        assert_eq!(steps(&harness)[2], folie_show::Step::Preset(folie_fixture::FeatureGroup::Color, 1));
        harness.get_by_label("1 couleur").click();
        harness.run_steps(2);
        assert!(harness.query_by_label("Avancer").is_none(), "le premier pas ne peut pas avancer");
        harness.get_by_label("Retirer le pas").click();
        settle(&mut harness);
        assert_eq!(steps(&harness).len(), 4);
        harness.get_by_label("Arrondi").click();
        settle(&mut harness);
        assert!(harness.state().console.programmer_effects()[0].curve);
        // En ligne de commande : sur le dernier effet du programmer.
        command(&mut harness, "Step Delete 1");
        command(&mut harness, "Step Transition 0");
        let effect = &harness.state().console.programmer_effects()[0];
        assert_eq!((effect.steps.len(), effect.transition), (3, 0.0));
    }

    #[test]
    fn effects_window() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Effects,
            placement: Placement::at_size(egui::pos2(1520.0, 40.0), egui::vec2(620.0, 700.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2200.0, 1000.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 4);

        harness.get_by_label("3 Vague").click();
        settle(&mut harness);
        assert_eq!(harness.state().console.programmer_effects().len(), 1);
        harness.get_by_label("Effet « Vague » sur 4 cible(s)");
        assert_eq!(harness.state().snapshot.running_effects, 1);

        harness.get_by_label("Tap").click();
        harness.run_steps(1);
        harness.get_by_label("Tap").click();
        settle(&mut harness);
        assert!(harness.state().console.tempo() > 120.0, "deux taps rapprochés : tempo rapide");
        assert!(harness.state().file.dirty, "le tempo est enregistré dans le show");
        let tempo = harness.state().console.tempo();
        harness.get_by_label("Tap M2").click();
        harness.run_steps(1);
        harness.get_by_label("Tap M2").click();
        settle(&mut harness);
        let console = &harness.state().console;
        assert!(console.speed_master(2).unwrap() > 120.0, "master 2 tapé");
        assert_eq!((console.speed_master(1), console.tempo()), (Some(120.0), tempo), "le reste ne bouge pas");

        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("effects.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        harness.get_by_label("Plage 0–100 %"); // plage du Dimmer de la vague, en violet

        harness.get_by_label("Arrêter").click();
        settle(&mut harness);
        assert!(harness.state().console.programmer_effects().is_empty());
        assert_eq!(harness.state().snapshot.running_effects, 0);

        // Le Cercle tourne autour de la position en cours : ses deux lignes sont relatives.
        harness.get_by_label("4 Cercle").click();
        settle(&mut harness);
        assert_eq!(harness.get_all_by_label("Plage -10 à +10 % autour de la valeur").count(), 2);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("effects-relative.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        // La plage du Pan à la souris : poignée droite, bande entière, Option pour la symétrie.
        let bar = harness.get_all_by_label("Plage -10 à +10 % autour de la valeur").next().unwrap().rect();
        let x = |v: f32| bar.left() + bar.width() * (v + 100.0) / 200.0;
        let y = bar.center().y;
        let gesture = |h: &mut Harness<'_, FolieApp>, from: f32, to: f32, modifiers: egui::Modifiers| {
            h.hover_at(egui::pos2(from, y));
            h.run_steps(1);
            let press = |x: f32, pressed| egui::Event::PointerButton {
                pos: egui::pos2(x, y),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers,
            };
            h.event_modifiers(press(from, true), modifiers);
            h.run_steps(1);
            for i in 1..=8 {
                h.event_modifiers(egui::Event::PointerMoved(egui::pos2(from + (to - from) * i as f32 / 8.0, y)), modifiers);
                h.run_steps(1);
            }
            h.event_modifiers(press(to, false), modifiers);
            h.run_steps(2);
        };
        let pan = |h: &Harness<'_, FolieApp>| {
            let line = &h.state().console.programmer_effects()[0].lines[0];
            (line.low, line.high)
        };
        gesture(&mut harness, x(10.0), x(30.0), egui::Modifiers::NONE);
        assert_eq!(pan(&harness), (-10.0, 30.0), "seule la poignée droite a bougé");
        gesture(&mut harness, x(0.0), x(-20.0), egui::Modifiers::NONE);
        assert_eq!(pan(&harness), (-30.0, 10.0), "la bande entière, même largeur");
        gesture(&mut harness, x(10.0), x(20.0), egui::Modifiers::ALT);
        assert_eq!(pan(&harness), (-40.0, 20.0), "symétrique autour du centre de la bande (-10)");
        gesture(&mut harness, x(80.0), x(80.0), egui::Modifiers::NONE);
        assert_eq!(pan(&harness), (-40.0, 20.0), "un clic dans le vide ne fait rien");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            // Pendant un glissé de la poignée droite : la valeur s'affiche au-dessus.
            let hold = |x: f32, pressed| egui::Event::PointerButton {
                pos: egui::pos2(x, y),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            harness.hover_at(egui::pos2(x(20.0), y));
            harness.run_steps(1);
            harness.event(hold(x(20.0), true));
            harness.run_steps(1);
            for i in 1..=6 {
                harness.hover_at(egui::pos2(x(20.0 + 4.0 * i as f32), y));
                harness.run_steps(1);
            }
            let path = std::path::Path::new(&dir).join("range-drag.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
            harness.event(hold(x(44.0), false));
            harness.run_steps(2);
        }

        // Le Pan repasse en absolu : de 0 à 100 %.
        harness.get_all_by_label("Absolu").next().unwrap().click();
        harness.run_steps(2);
        let pan = harness.state().console.programmer_effects()[0].lines[0].clone();
        assert!(!pan.relative && pan.low == 0.0 && pan.high == 100.0, "{pan:?}");
        harness.get_by_label("Plage 0–100 %");

        // Le Programmer montre l'effet de chaque paramètre et permet de l'arrêter.
        harness.get_by_label("Cercle · 0–100 %"); // le Pan, repassé en absolu
        harness.get_by_label("Cercle · ±10 %"); // le Tilt, toujours relatif
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("programmer-effects.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("Cercle  ×").click();
        settle(&mut harness);
        assert!(harness.state().console.programmer_effects().is_empty(), "arrêté depuis le Programmer");
        assert!(harness.query_by_label("Cercle · ±10 %").is_none());

        // Chenillard : son carré n'est allumé que 20 % du cycle. Puis le Scintillement, aléatoire.
        harness.get_by_label("2 Chenillard").click();
        settle(&mut harness);
        let described = |text: &'static str| By::new().predicate(move |n| n.description().as_deref() == Some(text));
        harness.get(described("Part du cycle où le carré est allumé : Dimmer")).set_value_accesskit(20.0);
        harness.run_steps(2);
        assert_eq!(harness.state().console.programmer_effects()[0].lines[0].duty, 20.0);
        harness.get_by_label("7 Scintillement").click();
        settle(&mut harness);
        let sparkle = &harness.state().console.programmer_effects()[1];
        assert_eq!(sparkle.lines[0].waveform, folie_show::Waveform::Random);
        // Fondu de sortie du Chenillard : 2 s pour s'effacer.
        let fade_out = By::new().predicate(|n| n.description().as_deref() == Some("Secondes pour qu'il s'efface à son arrêt, au lieu de couper net"));
        harness.get_all(fade_out).next().unwrap().set_value_accesskit(2.0);
        harness.run_steps(2);
        assert_eq!(harness.state().console.programmer_effects()[0].fade_out, 2.0);

        // Mes effets : le Chenillard réglé, enregistré, renommé, puis relancé d'un clic.
        harness.get_by_label("Vide : « Au pool » sur un effet en cours l'enregistre ici.");
        harness.get_all_by_label("Au pool").next().unwrap().click();
        harness.run_steps(2);
        assert!(harness.state().file.dirty, "Mes effets sont enregistrés dans le show");
        harness.get_by_label("1 Chenillard").click_secondary();
        harness.run_steps(2);
        let name = harness.get_by_role_and_label(Role::TextInput, "Nom");
        name.focus();
        name.type_text(" court");
        harness.run_steps(1);
        harness.get_by_label("Renommer").click();
        harness.run_steps(2);
        let pool = &harness.state().console.show.effect_pool;
        assert_eq!((pool[&1].name.as_str(), pool[&1].lines[0].duty, pool[&1].fade_out), ("Chenillard court", 20.0, 2.0));
        harness.get_by_label("1 Chenillard court").click();
        settle(&mut harness);
        assert_eq!(harness.state().console.programmer_effects().len(), 3);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("effects-pool.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("effects-duty-random.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
    }

    #[test]
    fn executor_pages_and_fixed_executors() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Executors,
            placement: Placement::at_size(egui::pos2(900.0, 820.0), egui::vec2(1350.0, 700.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2300.0, 1600.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 1 At 100");
        command(&mut harness, r#"Store Cue 1 Fade 0 "Face""#);
        command(&mut harness, "ClearAll");
        let described = |text: &'static str| By::new().predicate(move |n| n.description().as_deref() == Some(text));
        let executor_number = |h: &Harness<'_, FolieApp>, label: &str| {
            h.query_all(By::new().role(Role::Button).label(label)).any(|n| n.rect().min.y > 800.0)
        };

        // Page suivante : les places de la page 2 sont vides.
        harness.get(described("Page suivante (Page +)")).click();
        harness.run_steps(2);
        assert_eq!(harness.state().console.page(), 2);
        assert!(executor_number(&harness, "2.1") && executor_number(&harness, "2.20"));
        assert!(!executor_number(&harness, "1"), "l'executor 1 n'est pas sur la page 2");

        // Store sur la place 3 de la page 2.
        command(&mut harness, "Fixture 2 At 100");
        harness.key_press(egui::Key::Escape);
        harness.key_press(egui::Key::S);
        harness.run_steps(2);
        harness.get_all_by_label("Enregistrer ici").nth(2).unwrap().click();
        settle(&mut harness);
        harness.get_by_label("Cue 1 enregistrée sur l'executor 2.3 (fondu 2 s)");
        command(&mut harness, "ClearAll");
        assert!(harness.state().console.show.executors.contains_key(&103));

        // L'executor 1, fixé, reste à sa place sur la page 2.
        command(&mut harness, "Fix Executor 1.1");
        assert!(executor_number(&harness, "1"), "fixé : présent sur la page 2");
        harness.get_by_label("Go · fixe");

        // Nom de la page, enregistré dans le show.
        let name = harness.get_by_role_and_label(Role::TextInput, "Nom de la page");
        name.focus();
        name.type_text("Acte 2");
        harness.run_steps(1);
        harness.key_press(egui::Key::Enter);
        settle(&mut harness);
        assert_eq!(harness.state().console.page_name(2), "Acte 2");
        assert!(harness.state().file.dirty);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("executor-pages.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        // Retour à la page 1 : l'executor 2.3 n'y est plus, l'executor 1 si.
        harness.get(described("Page précédente (Page -)")).click();
        harness.run_steps(2);
        assert_eq!(harness.state().console.page(), 1);
        assert!(executor_number(&harness, "1") && !executor_number(&harness, "2.3"));
    }

    /// Actif, éteint, en fondu : l'état de chaque executor se lit de loin.
    /// Un executor à deux faders prend la place suivante ; le second a sa fonction.
    #[test]
    fn wide_executor_shows_its_extra_fader() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Executors,
            placement: Placement::at_size(egui::pos2(900.0, 820.0), egui::vec2(1350.0, 700.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2300.0, 1600.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 4);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 1 At 100");
        command(&mut harness, "Store Executor 2");
        command(&mut harness, "ClearAll");
        let described = |text: &'static str| By::new().predicate(move |n| n.description().as_deref() == Some(text));
        let number = |h: &Harness<'_, FolieApp>, n: &'static str| {
            h.query_all(By::new().label(n)).filter(|b| b.rect().min.y > 820.0 && b.rect().min.y < 950.0).count()
        };
        assert_eq!(number(&harness, "3"), 1, "la place 3 est visible");
        let options = folie_show::ExecutorOptions {
            extra_faders: [Some(folie_show::FaderFunction::Speed), None],
            fade_all: true,
            ..Default::default()
        };
        harness.state_mut().console.set_executor_options(2, options).unwrap();
        command(&mut harness, "Go Executor 2");
        settle(&mut harness);
        assert_eq!(harness.get_all(described("Fader Master de l'executor 2")).count(), 1);
        assert_eq!(harness.get_all(described("Fader Vitesse de l'executor 2")).count(), 1);
        assert_eq!(number(&harness, "3"), 0, "la carte de l'executor 2 recouvre la place 3");
        harness.get_by_label("× 1.00"); // la vitesse au repos, au milieu
        let found = harness.query_by_label("Go · mène tout").is_some();
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let image = harness.render().expect("rendu");
            let window = image::imageops::crop_imm(&image, 900, 820, 1350, 700).to_image();
            window.save(std::path::Path::new(&dir).join("executors-wide.png")).expect("écriture de l'image");
        }
        assert!(found, "repère « mène tout » sur la carte");
    }

    #[test]
    fn executor_state_at_a_glance() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Executors,
            placement: Placement::at_size(egui::pos2(900.0, 820.0), egui::vec2(1350.0, 700.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2300.0, 1600.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 4);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 1 At 100");
        command(&mut harness, r#"Store Cue 1 Fade 0 "Face""#);
        for (fixture, executor) in [(2, 2), (3, 3), (4, 11)] {
            command(&mut harness, "ClearAll");
            command(&mut harness, &format!("Fixture {fixture} At 100"));
            command(&mut harness, &format!("Store Executor {executor}"));
        }
        command(&mut harness, "ClearAll");
        command(&mut harness, "Go Executor 1");
        command(&mut harness, "Go Executor 11");
        // L'executor 3 part sur son fondu de 2 s : la capture le prend en route.
        command(&mut harness, "Go Executor 3");

        let executors = &harness.state().snapshot.executors;
        assert!(executors[&1].cue.is_some() && executors[&11].cue.is_some());
        assert!(executors[&3].in_transition(), "fondu en cours");
        assert!(executors.get(&2).is_none_or(|s| s.cue.is_none()), "l'executor 2 reste éteint");
        assert_eq!(harness.get_all_by_label("› fin de séquence").count(), 3, "executors 1, 3 et 11");
        harness.get_by_label("› 1"); // l'executor 2, éteint
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let image = harness.render().expect("rendu");
            let window = image::imageops::crop_imm(&image, 900, 820, 1350, 700).to_image();
            window.save(std::path::Path::new(&dir).join("executors-state.png")).expect("écriture de l'image");
        }

        // GO principal : Espace lance l'executor sélectionné, ici le 2, encore éteint.
        harness.get_all(By::new().role(Role::Button).label("2")).find(|n| n.rect().min.y > 800.0).unwrap().click();
        harness.run_steps(2);
        assert_eq!(harness.state().console.selected_executor(), 2);
        // Le GO principal, dans la barre du haut et dans la fenêtre, dit ce qu'il va lancer.
        assert_eq!(harness.get_all_by_label("Exec 2").count(), 2);
        harness.key_press(egui::Key::Space);
        settle(&mut harness);
        assert!(harness.state().snapshot.executors[&2].cue.is_some(), "Espace : Go sur l'executor 2");
        harness.get_by_label("Go executor 2");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let image = harness.render().expect("rendu");
            let window = image::imageops::crop_imm(&image, 900, 820, 1350, 700).to_image();
            window.save(std::path::Path::new(&dir).join("executors-main-go.png")).expect("écriture de l'image");
        }
        // Le bouton GO fait de même ; son Back est celui de l'executor sélectionné.
        let described = |text: &'static str| By::new().predicate(move |n| n.description().as_deref() == Some(text));
        assert_eq!(harness.get_all(described("GO principal : Back executor 2")).count(), 2);
        command(&mut harness, "Off Executor 2");
        let go_keys = |h: &Harness<'_, FolieApp>| h.get_all(By::new().role(Role::Button).label("GO")).map(|n| n.rect()).collect::<Vec<_>>();
        assert!(go_keys(&harness).iter().any(|r| r.max.y < 80.0), "GO dans la barre du haut");
        harness.get_all(By::new().role(Role::Button).label("GO")).find(|n| n.rect().min.y > 800.0).unwrap().click();
        settle(&mut harness);
        assert!(harness.state().snapshot.executors[&2].cue.is_some(), "bouton GO de la fenêtre");
        command(&mut harness, "Off Executor 2");
        harness.get_all(By::new().role(Role::Button).label("GO")).find(|n| n.rect().max.y < 80.0).unwrap().click();
        settle(&mut harness);
        assert!(harness.state().snapshot.executors[&2].cue.is_some(), "bouton GO de la barre du haut");
        // La commande « Executor 11 » change l'executor du GO principal (utilisable dans
        // une macro) ; « Go » tout court part sur lui.
        command(&mut harness, "Off Executor 2");
        command(&mut harness, "Executor 11");
        assert_eq!(harness.state().console.selected_executor(), 11);
        assert_eq!(harness.get_all_by_label("Exec 11").count(), 2);
        // Pendant la saisie d'une commande, Espace reste une espace.
        harness.get_by_role_and_label(Role::TextInput, "Commande").focus();
        harness.run_steps(1);
        harness.key_press(egui::Key::Space);
        settle(&mut harness);
        assert!(harness.state().snapshot.executors.get(&2).is_none_or(|s| s.cue.is_none()), "Espace tapée dans la commande");
    }

    #[test]
    fn executor_options_menu_chaser_and_release() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Executors,
            placement: Placement::at_size(egui::pos2(900.0, 700.0), egui::vec2(1350.0, 700.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2300.0, 1600.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 1 At 100");
        command(&mut harness, r#"Store Cue 1 Fade 0 "Jardin""#);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 2 At 100");
        command(&mut harness, r#"Store Cue Fade 0 "Cour""#);
        command(&mut harness, "ClearAll");

        // Clic droit sur le numéro de l'executor 1 : les deux colonnes d'options.
        harness.get_all(By::new().role(Role::Button).label("1")).find(|n| n.rect().min.y > 700.0).unwrap().click_secondary();
        harness.run_steps(2);
        for label in ["Chenillard (les cues défilent seules)", "Aller-retour", "Ooo : s'éteint quand tout est repris", "Kill", "Swop"] {
            harness.get_all_by_label(label).next().unwrap().click();
            harness.run_steps(2);
        }
        harness.get_all_by_label("Kill").nth(1).unwrap().click(); // celui des protections
        harness.run_steps(2);
        harness.get_by_label("= 0,50 s par pas");
        harness.get_by_label("Suivre le tempo du show");
        harness.get_by_label("M2").click();
        harness.run_steps(2);
        harness.get_by_label("Suivre le master de vitesse 2");
        let x = harness.state().console.show.executors[&1];
        assert_eq!(x.options.speed_master, Some(2));
        assert_eq!(x.mode, folie_show::ExecutorMode::Swop, "le dernier mode cliqué");
        assert!(x.options.chaser && x.options.ooo);
        assert!(x.options.kill_protect, "« Kill » de la colonne Protections");
        assert_eq!(x.options.chaser_settings.direction, folie_show::ChaserDirection::Bounce);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("executor-options.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);
        harness.get_by_label("Swop · chenillard 120 · vitesse M2 · Ooo");

        // Le chenillard tourne : les deux cues défilent.
        let options = folie_show::ExecutorOptions { chaser: true, ..Default::default() };
        harness.state_mut().console.set_executor_options(1, options).unwrap();
        harness.state_mut().console.set_executor_mode(1, folie_show::ExecutorMode::Go).unwrap();
        settle(&mut harness);
        harness.state_mut().console.press(1).unwrap();
        settle(&mut harness);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..12 {
            settle(&mut harness);
            seen.extend(harness.state().snapshot.executors[&1].cue);
        }
        assert_eq!(seen.len(), 2, "deux pas joués");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("executor-chaser.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        // Release depuis la fenêtre Programmer.
        command(&mut harness, "Fixture 1");
        harness.get_by_label("Release").click();
        harness.run_steps(2);
        assert!(!harness.state().console.released().is_empty());
    }

    #[test]
    fn tracking_window_shows_origins() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Tracking,
            placement: Placement::at_size(egui::pos2(1400.0, 40.0), egui::vec2(760.0, 560.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2200.0, 1000.0));
        harness.get_by_label("Aucune cue : enregistrez des cues sur cet executor pour suivre leurs valeurs.");
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 1 At 100");
        command(&mut harness, r#"Store Cue 1 Fade 0 "Face""#);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 2 At 50");
        command(&mut harness, r#"Store Cue 2 Fade 0 "Contre""#);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 1 At 30");
        command(&mut harness, r#"Store Preset 1.1 "Demi""#);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 1");
        command(&mut harness, "Preset 1.1");
        command(&mut harness, r#"Store Cue 3 Fade 0 "Demi""#);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Goto Cue 2");
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num1); // ferme le Patch, qui la recouvre
        settle(&mut harness);

        let described = |text: &'static str| By::new().predicate(move |n| n.description().as_deref() == Some(text));
        harness.get_by_label("2 Contre"); // en-tête de colonne
        harness.get_by_label("1 · Rush MH 6 Wash 1");
        // Dimmer de la fixture 1 : enregistré en cue 1, suivi en cue 2, preset en cue 3.
        harness.get(described("Enregistrée dans la cue 1 Face"));
        assert!(harness.query_all(described("Suivie depuis la cue 1 Face")).count() >= 1);
        harness.get(described("Enregistrée dans la cue 3 Demi · preset 1.1 « Demi »"));
        harness.get_by_label("P1.1");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("tracking.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        // Clic droit sur une valeur enregistrée : temps propres du paramètre dans la cue.
        harness.get(described("Enregistrée dans la cue 1 Face")).click_secondary();
        harness.run_steps(2);
        harness.get(described("Fondu de Dimmer, fixture 1, cue 1")).set_value_accesskit(4.0);
        harness.run_steps(2);
        harness.get(described("Délai de Dimmer, fixture 1, cue 1")).set_value_accesskit(1.0);
        harness.run_steps(2);
        let cue1 = harness.state().console.show.sequences[&1].cues[&folie_show::CueNumber::whole(1)].clone();
        let timing = cue1.param_times[&folie_fixture::FixtureId(1)]["Dimmer"];
        assert_eq!((timing.fade, timing.delay), (Some(4.0), Some(1.0)));
        assert!(harness.state().file.dirty);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("tracking-times.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        // « × » : le paramètre reprend le temps de la cue.
        harness.get_all(described("Reprendre le temps de la cue")).next().unwrap().click(); // celui du fondu
        harness.run_steps(2);
        let cue1 = harness.state().console.show.sequences[&1].cues[&folie_show::CueNumber::whole(1)].clone();
        assert_eq!(cue1.param_times[&folie_fixture::FixtureId(1)]["Dimmer"].fade, None);
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);

        // Une valeur suivie, réglée dans la cue 2 : elle y est enregistrée, puis retirée.
        let value_of = |h: &Harness<'_, FolieApp>, cue: u32, fixture: u32| {
            let cue = &h.state().console.show.sequences[&1].cues[&folie_show::CueNumber::whole(cue)];
            cue.values.get(&FixtureId(fixture)).and_then(|p| p.get("Dimmer")).copied()
        };
        harness.get(described("Suivie depuis la cue 1 Face")).click_secondary();
        harness.run_steps(2);
        harness.get_by_label("Changer la valeur l'enregistre dans cette cue.");
        harness.get(described("Valeur de Dimmer, fixture 1, cue 2")).set_value_accesskit(40.0);
        harness.run_steps(2);
        assert_eq!(value_of(&harness, 2, 1), Some(folie_show::CueValue::Value(26_214)), "40 %");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("tracking-value.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("Retirer de la cue").click();
        harness.run_steps(2);
        assert_eq!(value_of(&harness, 2, 1), None, "la cue 2 reprend la valeur suivie");
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);

        // Un preset choisi dans le menu, puis un relâchement.
        harness.get(described("Enregistrée dans la cue 1 Face · temps propres 0s +1")).click_secondary();
        harness.run_steps(2);
        harness.get(described("Preset de Dimmer, fixture 1, cue 1")).click();
        harness.run_steps(2);
        harness.get_by_label("1.1 Demi").click();
        harness.run_steps(2);
        assert_eq!(value_of(&harness, 1, 1), Some(folie_show::CueValue::Preset(FeatureGroup::Dimmer, 1)));
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);
        harness.get(described("Suivie depuis la cue 2 Contre")).click_secondary();
        harness.run_steps(2);
        harness.get_by_label("Relâcher ici").click();
        harness.run_steps(2);
        assert_eq!(value_of(&harness, 3, 2), Some(folie_show::CueValue::Release));
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);

        // Block : la cue 2 écrit en dur ce qu'elle suivait, repéré par un « B ».
        command(&mut harness, "Block Cue 2");
        let blocked = By::new().predicate(|n| n.description().is_some_and(|d| d.starts_with("Bloquée dans la cue 2 Contre")));
        assert_eq!(harness.query_all(blocked).count(), 1, "le Dimmer de la fixture 1, suivi depuis la cue 1");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("tracking-block.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        command(&mut harness, "Unblock Cue 2");
        let blocked = By::new().predicate(|n| n.description().is_some_and(|d| d.starts_with("Bloquée dans la cue 2")));
        assert_eq!(harness.query_all(blocked).count(), 0);
        // La cue 3 répète le preset 1.1 que la cue 1 tient désormais : elle est repérée aussi.
        harness.get(By::new().predicate(|n| n.description().is_some_and(|d| d.starts_with("Bloquée dans la cue 3 Demi"))));

        // Seulement les changements : les valeurs suivies disparaissent.
        harness.get_by_label("Seulement les changements").click();
        harness.run_steps(2);
        assert_eq!(harness.query_all(described("Suivie depuis la cue 1 Face")).count(), 0);
        harness.get(described("Enregistrée dans la cue 1 Face · preset 1.1 « Demi » · temps propres 0s +1"));
    }

    /// Clic droit sur une cue (Tracking, Cues) : elle se charge dans le programmer, ici en
    /// blind pour préparer la cue suivante ; `Update` la réécrit sans que la scène bouge.
    #[test]
    fn load_a_cue_from_the_windows_and_update_it_in_blind() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        let window = |kind, x: f32, y: f32, w: f32, h: f32| WindowState {
            kind,
            placement: Placement::at_size(egui::pos2(x, y), egui::vec2(w, h)),
            preset_family: None,
        };
        workspace.windows.push(window(WindowKind::Tracking, 1400.0, 40.0, 760.0, 420.0));
        workspace.windows.push(window(WindowKind::Cues, 1400.0, 500.0, 760.0, 380.0));
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2200.0, 1000.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 1 At 100");
        command(&mut harness, r#"Store Cue 1 Fade 0 "Face""#);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 2 At 50");
        command(&mut harness, r#"Store Cue 2 Fade 0 "Contre""#);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Goto Cue 1");
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num1); // ferme le Patch
        settle(&mut harness);
        assert_eq!((output(&harness, 2), output(&harness, 16)), (255, 0), "cue 1 sur scène");
        command(&mut harness, "Blind");
        let feedback = |h: &Harness<'_, FolieApp>| h.state().command_line.feedback.clone().map(|f| f.1).unwrap_or_default();

        // Tracking : clic droit sur l'en-tête de la cue 2, état suivi.
        harness.get_by_label("2 Contre").click_secondary();
        harness.run_steps(2);
        harness.get_by_label("Charger dans le programmer blind");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("tracking-load-cue.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("État suivi").click();
        settle(&mut harness);
        assert!(feedback(&harness).contains("chargée (état suivi, en blind)"), "{}", feedback(&harness));
        assert_eq!(harness.state().console.programmer().len(), 2, "fixture 1 suivie, fixture 2");
        assert_eq!(output(&harness, 16), 0, "blind : rien ne bouge");

        command(&mut harness, "Fixture 2 At 80");
        command(&mut harness, "Update");
        assert_eq!(feedback(&harness), "Cue 2 de l'executor 1 mise à jour : 1 valeur changée, 1 déjà identique laissée");
        let cue2 = |h: &Harness<'_, FolieApp>| h.state().console.show.sequences[&1].cues[&folie_show::CueNumber::whole(2)].clone();
        assert!(!cue2(&harness).values.contains_key(&folie_fixture::FixtureId(1)), "la fixture 1 reste suivie");
        assert_eq!(output(&harness, 16), 0, "toujours la cue 1 sur scène");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("update-cue.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        // Cues : clic droit sur la ligne, valeurs propres.
        command(&mut harness, "ClearAll");
        harness.get_by_label("Contre").click_secondary();
        harness.run_steps(2);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("cues-load-cue.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("Valeurs propres").click();
        settle(&mut harness);
        assert!(feedback(&harness).contains("chargée (valeurs propres, en blind)"), "{}", feedback(&harness));
        assert_eq!(harness.state().console.programmer().len(), 1, "seulement la fixture 2");
        command(&mut harness, "Blind Off");
        command(&mut harness, "Go");
        assert_eq!(output(&harness, 16), 204, "la cue 2 retouchée : 80 %");
    }

    #[test]
    fn dmx_command_shows_forced_channels_in_the_top_bar() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(1600.0, 900.0));
        let feedback = |h: &Harness<'_, FolieApp>| h.state().command_line.feedback.clone().map(|f| f.1).unwrap_or_default();
        command(&mut harness, "Dmx 1 Thru 3 + 2.10 At 0 Thru 255");
        settle(&mut harness);
        assert!(feedback(&harness).contains("4 canaux forcés de 0 à 255"), "{}", feedback(&harness));
        assert_eq!(output(&harness, 3), 170);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("dmx-forced-chip.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("4 canaux forcés").click();
        settle(&mut harness);
        assert!(harness.state().snapshot.channel_overrides.iter().all(|u| u.iter().all(Option::is_none)));
        assert!(harness.query_by_label("4 canaux forcés").is_none());
    }

    #[test]
    fn dmx_output_window_forces_and_releases_channels() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Output,
            placement: Placement::at_size(egui::pos2(40.0, 820.0), egui::vec2(1100.0, 720.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2000.0, 1600.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 1 At 100");
        settle(&mut harness);
        harness.get_by_label("Canaux de l'univers 1");
        harness.get_by_label("virtuelle"); // nom de la sortie donné par le moteur

        // Page 2 des faders (canaux 17 à 32), puis le canal 20 forcé d'un clic au milieu du fader.
        let described = |text: &'static str| By::new().predicate(move |n| n.description().as_deref() == Some(text));
        harness.get(described("Page suivante")).click();
        harness.run_steps(2);
        harness.get_by_label("canaux 17–32");
        harness.get_by_role_and_label(Role::Slider, "Canal 20").click();
        settle(&mut harness);
        let forced = output(&harness, 20);
        assert!((120..=135).contains(&forced), "canal 20 forcé vers la moitié : {forced}");
        assert!(harness.state().snapshot.channel_overrides[0][19].is_some());
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("output.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        harness.get_by_label("Relâcher les canaux forcés (1)").click();
        settle(&mut harness);
        assert!(harness.state().snapshot.channel_overrides[0][19].is_none(), "canal rendu au moteur");
        assert!(harness.query_by_label("Relâcher les canaux forcés (1)").is_none());
    }

    /// Grille de Sortie DMX : glisser choisit une plage, Cmd-clic en ajoute un ; la barre
    /// Sélection les règle ensemble et donne la commande Dmx équivalente.
    #[test]
    fn dmx_grid_selects_several_channels() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Output,
            placement: Placement::at_size(egui::pos2(40.0, 820.0), egui::vec2(1100.0, 720.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2000.0, 1600.0));
        settle(&mut harness);
        let grid = harness.get_by_label("Canaux de l'univers 1").rect();
        let cell = egui::vec2(grid.width() / 32.0, grid.height() / 16.0);
        // Centre de la case d'un canal (32 par ligne).
        let at = |channel: u16| {
            let i = channel as f32 - 1.0;
            grid.min + egui::vec2((i % 32.0).floor() * cell.x + cell.x / 2.0, (i / 32.0).floor() * cell.y + cell.y / 2.0)
        };
        let button = |pos, pressed, modifiers| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers };
        let none = egui::Modifiers::NONE;
        // Glisser de 3 à 6.
        harness.hover_at(at(3));
        harness.run_steps(1);
        harness.event(button(at(3), true, none));
        harness.run_steps(1);
        for c in 4..=6 {
            harness.event(egui::Event::PointerMoved(at(c)));
            harness.run_steps(1);
        }
        harness.event(button(at(6), false, none));
        harness.run_steps(2);
        // Cmd-clic sur 10.
        let command_key = egui::Modifiers::COMMAND;
        harness.hover_at(at(10));
        harness.event_modifiers(button(at(10), true, command_key), command_key);
        harness.event_modifiers(button(at(10), false, command_key), command_key);
        harness.run_steps(2);
        let chosen: Vec<u16> = harness.state().grid_selection.channels.iter().copied().collect();
        assert_eq!(chosen, [3, 4, 5, 6, 10]);
        harness.get_by_label("5 canaux");

        harness.get_by_label("Plein").click();
        settle(&mut harness);
        let forced: Vec<Option<u8>> = [3, 6, 7, 10].iter().map(|c| harness.state().snapshot.channel_overrides[0][c - 1]).collect();
        assert_eq!(forced, [Some(255), Some(255), None, Some(255)]);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("output-selection.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("Éventail").click();
        settle(&mut harness);
        assert_eq!(harness.state().snapshot.channel_overrides[0][4], Some(128), "canal 5, au milieu");

        harness.get_by_label("Ligne de commande").click();
        harness.run_steps(2);
        assert_eq!(harness.state().command_line.input, "Dmx 3 Thru 6 + 10 At ");
        harness.get_by_label("Rendre").click();
        settle(&mut harness);
        assert!(harness.state().snapshot.channel_overrides[0].iter().all(Option::is_none));
        harness.get_by_label("Aucun").click();
        harness.run_steps(2);
        assert!(harness.query_by_label("5 canaux").is_none());
    }

    /// Faders DMX : repère bleu de la cue suivante, puis mode « Cue suivante » qui l'édite
    /// sans toucher la scène.
    #[test]
    fn dmx_faders_show_and_edit_the_next_cue() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Output,
            placement: Placement::at_size(egui::pos2(40.0, 820.0), egui::vec2(1100.0, 720.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2000.0, 1600.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 1 At 100");
        command(&mut harness, r#"Store Cue 1 Fade 0 "Face""#);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 2 At 50");
        command(&mut harness, r#"Store Cue 2 Fade 0 "Contre""#);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Goto Cue 1");
        settle(&mut harness);
        let described = |text: &'static str| By::new().predicate(move |n| n.description().as_deref() == Some(text));
        let shot = |h: &mut Harness<'_, FolieApp>, name: &str| {
            if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
                let path = std::path::Path::new(&dir).join(name);
                h.render().expect("rendu").save(&path).expect("écriture de l'image");
            }
        };

        // Repère : la cue 2 tient le Dimmer de la fixture 2 (canal 16) à 50 %.
        harness.get_by_label("Cue 2 « Contre »");
        harness.get(described("Canal 16 · cue suivante : 50"));
        harness.get(described("Canal 2 · cue suivante : 100")); // suivi depuis la cue 1
        shot(&mut harness, "faders-next-marker.png");

        harness.get_by_label("Cue suivante").click();
        harness.run_steps(2);
        harness.get(described("Canal 16 : Dimmer (coarse) de la fixture 2 · enregistrée dans la cue 2 « Contre »"));
        harness.get(described("Canal 2 : Dimmer (coarse) de la fixture 1 · suivie dans la cue 2 « Contre »"));
        shot(&mut harness, "faders-next-edit.png");

        // Clic au milieu du canal 2 : le Dimmer suivi est enregistré dans la cue 2, la scène ne bouge pas.
        let dimmer = |h: &Harness<'_, FolieApp>, fixture: u32| {
            let cue = &h.state().console.show.sequences[&1].cues[&folie_show::CueNumber::whole(2)];
            cue.values.get(&FixtureId(fixture)).and_then(|p| p.get("Dimmer")).copied()
        };
        harness.get_by_role_and_label(Role::Slider, "Canal 2").click();
        settle(&mut harness);
        let Some(folie_show::CueValue::Value(v)) = dimmer(&harness, 1) else { panic!("valeur écrite dans la cue 2") };
        assert!((120..=135).contains(&(v >> 8)), "vers la moitié : {v}");
        assert_eq!(output(&harness, 2), 255, "la cue 1 reste sur scène");
        assert!(harness.state().snapshot.channel_overrides[0][1].is_none(), "rien de forcé");
        assert!(harness.state().file.dirty);

        // Clic droit : retirer de la cue (de nouveau suivie), relâcher ici.
        harness.get_by_role_and_label(Role::Slider, "Canal 2").click_secondary();
        harness.run_steps(2);
        shot(&mut harness, "faders-next-menu.png");
        harness.get_by_label("Retirer de la cue").click();
        harness.run_steps(2);
        assert_eq!(dimmer(&harness, 1), None, "la cue 2 reprend la valeur suivie");
        harness.get_by_role_and_label(Role::Slider, "Canal 16").click_secondary();
        harness.run_steps(2);
        harness.get_by_label("Relâcher ici").click();
        harness.run_steps(2);
        assert_eq!(dimmer(&harness, 2), Some(folie_show::CueValue::Release));
        harness.get(described("Canal 16 : Dimmer (coarse) de la fixture 2 · relâché dans la cue 2 « Contre »"));

        harness.get(described("Page suivante")).click();
        harness.run_steps(2);
        harness.get(described("Canal 30 non patché : rien à écrire dans la cue"));
        shot(&mut harness, "faders-next-unpatched.png");
    }

    #[test]
    fn one_effect_stops_from_the_cue_menu() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Cues,
            placement: Placement::at_size(egui::pos2(1520.0, 40.0), egui::vec2(620.0, 480.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2300.0, 1000.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 1 Thru 2 At 50");
        command(&mut harness, "Effect 3");
        command(&mut harness, "Effect 4");
        command(&mut harness, r#"Store Cue 1 Fade 0 "Ouverture""#);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 1 At 80");
        command(&mut harness, r#"Store Cue 2 Fade 0 "Suite""#);
        command(&mut harness, "ClearAll");
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num1); // ferme le Patch
        harness.run_steps(2);

        harness.get_by_label("Suite").click_secondary();
        harness.run_steps(2);
        assert_eq!(harness.get_all_by_label("suivi depuis la cue 1").count(), 2, "Vague et Cercle");
        harness.get_all_by_label("Arrêter ici").nth(1).unwrap().click(); // le Cercle
        harness.run_steps(2);
        let stopped = |h: &Harness<'_, FolieApp>| {
            h.state().console.show.sequences[&1].cues[&folie_show::CueNumber::whole(2)].stopped_effects.clone()
        };
        assert_eq!(stopped(&harness).into_iter().collect::<Vec<_>>(), [(folie_show::CueNumber::whole(1), 1)]);
        harness.get_by_label("arrêté ici");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("cue-effects.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("Reprendre").click();
        harness.run_steps(2);
        assert!(stopped(&harness).is_empty());
    }

    #[test]
    fn artnet_output_from_the_dmx_window() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Output,
            placement: Placement::at_size(egui::pos2(40.0, 820.0), egui::vec2(1100.0, 720.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::at(dir.path()), workspace, egui::vec2(2000.0, 1600.0));
        assert!(harness.query_by_role_and_label(Role::Button, "Art-Net").is_none(), "pas de pastille tant qu'il est inactif");

        // Destination : ce Mac, puis Actif.
        harness.get_by_role_and_label(Role::TextInput, "Destination").focus();
        harness.run_steps(1);
        harness.key_combination_modifiers(egui::Modifiers::COMMAND, &[egui::Key::A]); // tout le texte
        harness.run_steps(1);
        harness.get_by_role_and_label(Role::TextInput, "Destination").type_text("127.0.0.1");
        harness.run_steps(1);
        harness.key_press(egui::Key::Enter);
        harness.run_steps(2);
        assert_eq!(harness.state().artnet.destination, "127.0.0.1");
        harness.get_all_by_label("Actif").next().unwrap().click(); // la première : Art-Net
        settle(&mut harness);
        assert!(harness.state().artnet.enabled);
        let names = harness.state().snapshot.output_names.clone();
        assert_eq!(names, ["virtuelle", "Art-Net 127.0.0.1 (0:0:0)"], "en plus de la sortie choisie");
        harness.get_by_role_and_label(Role::Button, "Art-Net"); // pastille de la barre du haut
        assert!(Storage::at(dir.path()).artnet().enabled, "gardé pour la prochaine fois");

        // Une console cherche les nodes (ArtPoll) : Folie répond et dit qui l'a vue.
        // (Dans les tests, le répondeur écoute un port libre plutôt que le 6454.)
        let console = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        console.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let responder = folie_dmx::artnet::PollResponder::start_on(
            "127.0.0.1:0".parse().unwrap(),
            console.local_addr().unwrap().port(),
            Default::default(),
        )
        .unwrap();
        let listening = responder.local_addr();
        harness.state_mut().artnet_poll = Some(responder);
        harness.state_mut().artnet_changed(); // annonce les univers envoyés
        harness.run_steps(2);
        harness.get_by_label("aucune console ne l'a interrogée");
        let mut poll = b"Art-Net\0".to_vec();
        poll.extend_from_slice(&[0x00, 0x20, 0, 14, 0, 0]);
        console.send_to(&poll, listening).unwrap();
        let mut reply = [0u8; 300];
        let (len, _) = console.recv_from(&mut reply).unwrap();
        assert_eq!((len, &reply[26..36]), (239, &b"Folie-DMX\0"[..]));
        assert_eq!((reply[173], reply[186]), (1, 0), "un port : l'univers 1, en 0:0:0");
        settle(&mut harness);
        harness.get_by_label("vue par 127.0.0.1 (il y a 0 s)");

        // Un projecteur patché sur l'univers 2 : l'Art-Net l'envoie aussi, en 0:0:1.
        harness.state_mut().fixtures_view.form.universe = 1;
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 1);
        settle(&mut harness);
        let names = harness.state().snapshot.output_names.clone();
        assert_eq!(names, ["virtuelle", "Art-Net 127.0.0.1 (0:0:0)", "Art-Net 127.0.0.1 (0:0:1)"]);
        harness.get_by_role_and_label(Role::CheckBox, "Univers 2");

        // L'univers 2 vers une autre console, sur l'Art-Net 5 ; l'univers 1 n'est plus envoyé.
        let route = crate::storage::ArtNetRoute { port_address: 5, destination: "127.0.0.2".into(), enabled: true, guest: false };
        harness.state_mut().artnet.routes.insert(1, route);
        harness.state_mut().artnet_changed();
        harness.get_by_role_and_label(Role::CheckBox, "Univers 1").click();
        settle(&mut harness);
        let names = harness.state().snapshot.output_names.clone();
        assert_eq!(names, ["virtuelle", "Art-Net 127.0.0.2 (0:0:5)"]);
        assert_eq!(Storage::at(dir.path()).artnet().route(1).port_address, 5, "gardé pour la prochaine fois");
        // Grille et faders : l'univers 2 se choisit au-dessus de la grille.
        harness.get_by_role_and_label(Role::Button, "Univers 2").click();
        settle(&mut harness);
        assert_eq!(harness.state().monitor_universe, 1);
        assert!(harness.state().snapshot.guest_output.is_empty(), "rien d'invité : pas de second calcul");

        // Univers 2 en invité : le moteur calcule ce qui part, et la grille peut le montrer.
        harness.get_all_by_role_and_label(Role::CheckBox, "invité").nth(1).unwrap().click();
        settle(&mut harness);
        assert!(harness.state().artnet.route(1).guest);
        assert!(Storage::at(dir.path()).artnet().route(1).guest, "gardé pour la prochaine fois");
        assert_eq!(harness.state().snapshot.guest_output.len(), 2);
        assert_ne!(harness.state().snapshot.output[1], folie_dmx::Universe::new(), "valeurs par défaut calculées");
        assert_eq!(harness.state().snapshot.guest_output[1], folie_dmx::Universe::new(), "rien de piloté : rien ne part");
        harness.get_by_role_and_label(Role::CheckBox, "Voir ce qui part en Art-Net").click();
        settle(&mut harness);
        assert!(harness.state().monitor_guest);

        // L'USB Pro sur l'univers 2.
        harness.state_mut().usb_universe = 1;
        harness.state_mut().artnet_changed();
        assert_eq!(Storage::at(dir.path()).usb_universe(), 1, "gardé pour la prochaine fois");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("artnet.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_role_and_label(Role::CheckBox, "Univers 1").click();
        settle(&mut harness);

        // Une adresse illisible : l'Art-Net se coupe et le dit.
        harness.state_mut().artnet.destination = "pas une adresse".into();
        harness.state_mut().artnet_changed();
        settle(&mut harness);
        assert!(!harness.state().artnet.enabled);
        assert_eq!(harness.state().snapshot.output_names, ["virtuelle"]);
        harness.get_by_label("Art-Net : adresse « pas une adresse » illisible (univers 1)");

        // sACN, univers 1 en multicast, en plus de la sortie virtuelle.
        harness.get_all_by_label("Actif").nth(1).unwrap().click();
        settle(&mut harness);
        assert!(harness.state().sacn.enabled);
        assert_eq!(harness.state().snapshot.output_names, ["virtuelle", "sACN univers 1 (multicast)"]);
        harness.get_by_label("sACN"); // pastille de la barre du haut
        assert!(Storage::at(dir.path()).sacn().enabled, "gardé pour la prochaine fois");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("sacn.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.state_mut().sacn.destination = "node ?".into();
        harness.state_mut().artnet_changed();
        settle(&mut harness);
        assert!(!harness.state().sacn.enabled);
        harness.get_by_label("sACN : adresse « node ? » illisible");
    }

    #[test]
    fn web_remote_from_the_top_bar() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = harness(Storage::at(dir.path()));
        harness.state_mut().remote_settings.port = 0; // port libre, choisi par le système
        assert!(harness.state().remote.is_none(), "coupée par défaut");

        harness.get_by_label("Télécommande").click();
        harness.run_steps(2);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("telecommande-coupee.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("Activer la télécommande").click();
        settle(&mut harness);
        let port = harness.state().remote.as_ref().expect("serveur démarré").port();
        let pin = harness.state().remote_settings.pin.clone();
        let playback_pin = harness.state().remote_settings.playback_pin.clone();
        for code in [&pin, &playback_pin] {
            assert!(code.len() == 4 && code.chars().all(|c| c.is_ascii_digit()), "{code}");
        }
        assert_ne!(pin, playback_pin);
        assert!(Storage::at(dir.path()).remote().enabled, "gardé pour la prochaine fois");
        harness.get_by_label(&pin);
        harness.get_by_label(&playback_pin);
        harness.get_by_label("Aucun appareil connecté");

        // Un téléphone : il change de page d'executors, la console suit et le lui renvoie.
        let (mut phone, _) = tungstenite::connect(format!("ws://127.0.0.1:{port}/ws?pin={pin}")).expect("connexion");
        // Lecture bornée : l'état n'est publié que si l'interface avance (machine lente, CI ARM).
        if let tungstenite::stream::MaybeTlsStream::Plain(tcp) = phone.get_mut() {
            tcp.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        }
        phone.send(tungstenite::Message::text(r#"{"type":"page","page":2}"#)).unwrap();
        for _ in 0..50 {
            settle(&mut harness);
            if harness.state().console.page() == 2 {
                break;
            }
        }
        assert_eq!(harness.state().console.page(), 2);
        let state = phone_state(&mut phone, &mut harness, |json| json["page"] == 2);
        assert_eq!(state["show"], "Sans titre");
        settle(&mut harness);
        harness.get_by_label("Télécommande · 1");
        harness.get_by_label("1 appareil connecté");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("telecommande.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        // Onglet Sons : le son du show arrive au téléphone ; permettre les sons au code
        // lecture ne relance pas le serveur (le téléphone reste connecté).
        let wav = dir.path().join("pluie.wav");
        write_wav(&wav, 1.0);
        harness.state_mut().import_sounds(std::slice::from_ref(&wav));
        harness.get_by_label("Le code lecture lance aussi les sons").click();
        settle(&mut harness);
        assert!(Storage::at(dir.path()).remote().playback_sounds);
        assert_eq!(harness.state().remote.as_ref().unwrap().port(), port);
        let state = phone_state(&mut phone, &mut harness, |json| {
            json["playback_sounds"] == true && json["sounds"][0]["duration"].is_number()
        });
        assert_eq!(state["sounds"][0]["name"], "pluie");
        assert!((state["sounds"][0]["duration"].as_f64().unwrap() - 1.0).abs() < 0.05);

        // Couper : le téléphone est déconnecté, le réglage retenu.
        harness.get_by_label("Couper la télécommande").click();
        settle(&mut harness);
        assert!(harness.state().remote.is_none());
        assert!(!Storage::at(dir.path()).remote().enabled);
        let closed = (0..100).any(|_| match phone.read() {
            Err(tungstenite::Error::Io(err)) if is_timeout(&err) => false,
            Err(_) => true,
            Ok(_) => false,
        });
        assert!(closed, "téléphone déconnecté");
    }

    fn is_timeout(err: &std::io::Error) -> bool {
        matches!(err.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)
    }

    /// Attend un message d'état qui vérifie `wanted`, en faisant avancer l'interface entre
    /// deux lectures ; échoue au bout de 30 s au lieu de bloquer.
    fn phone_state<S: std::io::Read + std::io::Write>(
        phone: &mut tungstenite::WebSocket<S>,
        harness: &mut Harness<'_, FolieApp>,
        wanted: impl Fn(&serde_json::Value) -> bool,
    ) -> serde_json::Value {
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while std::time::Instant::now() < deadline {
            match phone.read() {
                Ok(message) => {
                    let Ok(text) = message.to_text() else { continue };
                    let json: serde_json::Value = serde_json::from_str(text).unwrap();
                    if json["type"] == "state" && wanted(&json) {
                        return json;
                    }
                }
                Err(tungstenite::Error::Io(err)) if is_timeout(&err) => settle(harness),
                Err(err) => panic!("télécommande : {err}"),
            }
        }
        panic!("pas d'état attendu au bout de 30 s");
    }

    #[test]
    fn osc_from_the_top_bar() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = harness(Storage::at(dir.path()));
        // Ports choisis par le système ; retour vers le port d'où le client écrit.
        harness.state_mut().osc_settings.port = 0;
        harness.state_mut().osc_settings.reply_port = 0;
        harness.get_by_label("Télécommande").click();
        harness.run_steps(2);
        harness.get_by_role_and_label(Role::TextInput, "Autorisés").focus();
        harness.run_steps(1);
        harness.get_by_role_and_label(Role::TextInput, "Autorisés").type_text("127.0.0.1, 192.168.1.30");
        harness.run_steps(1);
        harness.key_press(egui::Key::Enter);
        harness.run_steps(2);
        assert_eq!(harness.state().osc_settings.allowed, "127.0.0.1, 192.168.1.30");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("osc-coupe.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("Suivre les marqueurs de Reaper").click();
        harness.run_steps(2);
        assert!(harness.state().osc_settings.reaper_markers);
        harness.get_by_label("Activer l'OSC").click();
        settle(&mut harness);
        let port = harness.state().osc.as_ref().expect("OSC démarré").port();
        assert!(Storage::at(dir.path()).osc().enabled, "gardé pour la prochaine fois");

        // Un client : page 3, puis le retour d'état lui arrive.
        let client = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let packet = rosc::OscPacket::Message(rosc::OscMessage { addr: "/folie/page".into(), args: vec![rosc::OscType::Int(3)] });
        client.send_to(&rosc::encoder::encode(&packet).unwrap(), ("127.0.0.1", port)).unwrap();
        for _ in 0..50 {
            settle(&mut harness);
            if harness.state().console.page() == 3 {
                break;
            }
        }
        assert_eq!(harness.state().console.page(), 3);
        let mut buffer = [0u8; rosc::decoder::MTU];
        // Le premier envoi peut encore dire page 1 : on lit jusqu'à la page 3.
        let mut pages = Vec::new();
        for _ in 0..40 {
            let Ok((size, _)) = client.recv_from(&mut buffer) else { break };
            let Ok((_, rosc::OscPacket::Bundle(bundle))) = rosc::decoder::decode_udp(&buffer[..size]) else { continue };
            pages.extend(bundle.content.into_iter().filter_map(|p| match p {
                rosc::OscPacket::Message(m) if m.addr == "/folie/page" => m.args.first().cloned(),
                _ => None,
            }));
            if pages.last() == Some(&rosc::OscType::Int(3)) {
                break;
            }
        }
        assert_eq!(pages.last(), Some(&rosc::OscType::Int(3)), "{pages:?}");
        settle(&mut harness);
        harness.get_by_label("1 client entendu");
        harness.get_by_label("Télécommande · 1");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("osc.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("Couper l'OSC").click();
        settle(&mut harness);
        assert!(harness.state().osc.is_none());

        // Une adresse autorisée illisible : l'OSC ne démarre pas et le dit.
        harness.state_mut().osc_settings.allowed = "192.168.1".into();
        harness.state_mut().osc_settings.enabled = true;
        let ctx = harness.ctx.clone();
        harness.state_mut().osc_changed(&ctx);
        settle(&mut harness);
        assert!(harness.state().osc.is_none());
        harness.get_by_label("OSC : adresse autorisée « 192.168.1 » illisible");
    }

    #[test]
    fn cue_command_sends_osc_to_reaper() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Cues,
            placement: Placement::at_size(egui::pos2(1520.0, 40.0), egui::vec2(560.0, 380.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2300.0, 1400.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 1);
        command(&mut harness, "Fixture 1 At 100");
        command(&mut harness, r#"Store Cue 1 Fade 0 "Ouverture""#);
        command(&mut harness, "ClearAll");

        // Destination Reaper toute prête, puis dirigée vers un faux Reaper pour le test.
        harness.get_by_label("Télécommande").click();
        harness.run_steps(2);
        harness.get_by_label("Ajouter Reaper (127.0.0.1:8000)").click();
        settle(&mut harness);
        assert_eq!(harness.state().console.show.osc_destinations["Reaper"], "127.0.0.1:8000");
        assert!(harness.state().file.dirty, "enregistrée dans le show");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("osc-destinations.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);
        let reaper = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        reaper.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let address = reaper.local_addr().unwrap().to_string();
        harness.state_mut().console.set_osc_destination("Reaper", &address).unwrap();

        // Clic droit sur la cue : sa commande.
        harness.get_by_label("Ouverture").click_secondary();
        harness.run_steps(2);
        harness.get_by_role_and_label(Role::TextInput, "Au départ").focus();
        harness.run_steps(1);
        harness.get_by_role_and_label(Role::TextInput, "Au départ").type_text(r#"Osc "Reaper" "/marker" 1; Osc "Reaper" "/play""#);
        harness.run_steps(2);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("cue-command.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        // Le premier « Valider » est celui de la commande (le second, celui du timecode).
        harness.get_all_by_label("Valider").next().unwrap().click();
        settle(&mut harness);
        let number = folie_show::CueNumber::whole(1);
        assert_eq!(harness.state().console.show.sequences[&1].cues[&number].command, r#"Osc "Reaper" "/marker" 1; Osc "Reaper" "/play""#);
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);
        harness.get_by_label("CMD"); // repère sur la ligne de la cue

        // GO : Reaper reçoit le marqueur puis la lecture.
        command(&mut harness, "Go");
        settle(&mut harness);
        settle(&mut harness);
        let mut buffer = [0u8; 1024];
        let mut received = Vec::new();
        for _ in 0..2 {
            let (size, _) = reaper.recv_from(&mut buffer).expect("message OSC");
            let (_, rosc::OscPacket::Message(m)) = rosc::decoder::decode_udp(&buffer[..size]).unwrap() else { panic!() };
            received.push(m.addr);
        }
        assert_eq!(received, ["/marker", "/play"]);
        harness.get_by_label("OSC vers Reaper /play");
    }

    #[test]
    fn about_from_the_file_menu() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = harness(Storage::at(dir.path()));
        harness.get_by_label("Fichier").click();
        harness.run_steps(2);
        harness.get_all_by_label("À propos de Folie-DMX").last().unwrap().click(); // l'entrée du menu, pas le logo
        harness.run_steps(2);
        harness.get_by_label(&format!("Folie-DMX {}", env!("CARGO_PKG_VERSION")));
        harness.get_by_label("Console lumière inspirée des standards de l'industrie.");
        harness.get_by_label("Créée par Michaël Mambole");
        harness.get_by_label("Open Fixture Library");
        harness.get_by_label(&dir.path().display().to_string());
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("a-propos.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.run_steps(2); // la liste qui défile a pris sa taille
        harness.get_by_label("Fermer").click();
        harness.run_steps(2);
        assert!(!harness.state().about_open);
    }

    /// Fenêtre Son, sans ouvrir l'entrée audio (pas de micro pendant les tests).
    #[test]
    fn sound_window_reactions() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Sound,
            placement: Placement::at_size(egui::pos2(1500.0, 40.0), egui::vec2(620.0, 620.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2200.0, 1300.0));
        harness.get_by_label("Aucune : ajoutez-en une pour l'executor sélectionné.");
        harness.get_by_label("Ajouter une réaction").click();
        settle(&mut harness);
        let sound = |h: &Harness<'_, FolieApp>| h.state().console.show.sound.clone();
        assert_eq!(sound(&harness).reactions, [folie_show::sound::SoundReaction {
            executor: 1,
            reaction: folie_show::sound::Reaction::Step { every: 1 },
        }]);
        assert!(harness.state().file.dirty, "enregistré dans le show");

        // Pas sur le beat -> Fader au niveau, graves par défaut.
        // La liste du type de réaction affiche sa valeur, pas un libellé.
        harness.get(By::new().predicate(|n| n.value().as_deref() == Some("Pas sur le beat"))).click();
        harness.run_steps(2);
        harness.get_all_by_label("Fader au niveau").last().unwrap().click();
        settle(&mut harness);
        assert!(matches!(
            sound(&harness).reactions[0].reaction,
            folie_show::sound::Reaction::Fader { band: folie_show::sound::Band::Bass, .. }
        ));
        harness.get_by_label("Le tempo suit le beat").click();
        settle(&mut harness);
        assert!(sound(&harness).tempo);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("son.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        let described = |text: &'static str| By::new().predicate(move |n| n.description().as_deref() == Some(text));
        harness.get(described("Retirer cette réaction")).click();
        settle(&mut harness);
        assert!(sound(&harness).reactions.is_empty());
        assert!(harness.state().audio.is_none(), "l'entrée n'a pas été ouverte");
    }

    /// Interface simulée qu'on débranche et rebranche.
    struct Pluggable(std::sync::Arc<std::sync::atomic::AtomicBool>);

    impl folie_dmx::DmxOutput for Pluggable {
        fn name(&self) -> &str {
            "Enttec USB Pro (essai)"
        }
        fn send(&mut self, _universe: &folie_dmx::Universe) -> Result<(), folie_dmx::OutputError> {
            Ok(())
        }
        fn connected(&self) -> bool {
            self.0.load(std::sync::atomic::Ordering::Relaxed)
        }
    }

    #[test]
    fn unplugged_interface_is_shown_until_it_returns() {
        use std::sync::atomic::Ordering;
        let mut harness = harness(Storage::disabled());
        let plugged = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        harness.state_mut().output = OutputChoice::Port { path: "/dev/cu.essai".into(), kind: SerialInterface::UsbPro };
        let output = Box::new(Pluggable(plugged.clone()));
        harness.state().engine().send(Command::SetOutputs(vec![OutputBinding { universe: 0, output, guest: false }]));
        settle(&mut harness);
        harness.get_by_label("USB Pro");

        plugged.store(false, Ordering::Relaxed);
        settle(&mut harness);
        harness.get_by_label("USB Pro débranchée");
        harness.get_by_label("Enttec USB Pro (essai) débranchée : reconnexion automatique dès qu'elle revient");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("usb-debranchee.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        plugged.store(true, Ordering::Relaxed);
        settle(&mut harness);
        harness.get_by_label("USB Pro");
        harness.get_by_label("Enttec USB Pro (essai) reconnectée");
    }

    #[test]
    fn output_window_offers_each_interface_type_marked_untested() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Output,
            placement: Placement::at_size(egui::pos2(40.0, 620.0), egui::vec2(1300.0, 560.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::at(dir.path()), workspace, egui::vec2(1960.0, 1200.0));
        let port = |path: &str| PortCandidate { path: path.into(), is_ftdi: true, description: None, serial_number: None };
        // Ports et uDMX simulés : les tests ne regardent pas ce qui est branché sur la machine.
        harness.state_mut().ports = vec![port("/dev/cu.essai-introuvable")];
        harness.state_mut().udmx = vec![UdmxCandidate { bus: 1, address: 3, serial_number: Some("42".into()) }];
        settle(&mut harness);

        harness.get_by_role_and_label(Role::Button, "Virtuelle …").click();
        harness.run_steps(2);
        harness.get_by_label("/dev/cu.essai-introuvable  [FTDI]").hover();
        harness.run_steps(3);
        harness.get_by_label("Enttec DMX USB Pro et compatibles");
        harness.get_by_label("DMX4ALL (NanoDMX, Mini-USB-DMX, STAGE-PROFI) — non testée sur matériel");
        harness.get_by_label("uDMX (Anyma, n° 42) — non testée sur matériel");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("interfaces-menu.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        // Le port n'existe pas : l'ouverture échoue, la sortie ne change pas et le dit.
        harness.get_by_label("Enttec Open DMX USB, Eurolite USB-DMX512 et clones FTDI — non testée sur matériel").click();
        settle(&mut harness);
        assert_eq!(harness.state().output, OutputChoice::Virtual);
        let error = harness.state().error.clone().unwrap_or_default();
        assert!(error.starts_with("Ouverture de /dev/cu.essai-introuvable (Open DMX)"), "{error}");
        assert!(Storage::at(dir.path()).serial_interfaces().is_empty(), "rien de retenu pour un échec");

        // Une interface non testée en service : marquée dans la fenêtre et la pastille.
        harness.state_mut().output = OutputChoice::Port { path: "/dev/cu.essai".into(), kind: SerialInterface::Dmx4All };
        let output = Box::new(Pluggable(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true))));
        harness.state().engine().send(Command::SetOutputs(vec![OutputBinding { universe: 0, output, guest: false }]));
        settle(&mut harness);
        harness.get_by_role_and_label(Role::Button, "DMX4ALL …");
        harness.get_by_label("non testée sur matériel");
        harness.get_by_label("DMX4ALL");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("interface-non-testee.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        // Le type choisi pour un port est retenu.
        let kinds = BTreeMap::from([("/dev/cu.essai".to_string(), SerialInterface::Dmx4All)]);
        harness.state().file.storage.set_serial_interfaces(&kinds);
        assert_eq!(Storage::at(dir.path()).serial_interfaces(), kinds);
    }

    #[test]
    fn stage_draws_a_sunstrip_as_a_bar_of_cells() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Stage,
            placement: Placement::at_size(egui::pos2(1520.0, 40.0), egui::vec2(900.0, 560.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2500.0, 1000.0));
        choose_type(&mut harness, "Showtec Sunstrip Active MKII");
        harness.run_steps(2);
        harness.get_by_role_and_label(Role::ComboBox, "Mode").click();
        harness.run_steps(2);
        harness.get_by_label("Individual (10 canaux)").click();
        harness.run_steps(2);
        harness.get_by_label("Patcher").click();
        settle(&mut harness);
        command(&mut harness, "Clear"); // le patch vient de sélectionner tout le Sunstrip
        command(&mut harness, "Fixture 1.1 At 100");
        command(&mut harness, "Fixture 1.4 At 40");
        command(&mut harness, "Clear");
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num1); // ferme le Patch
        let described = |text: &'static str| By::new().predicate(move |n| n.description().as_deref() == Some(text));
        harness.get(described("Vue Face")).click();
        settle(&mut harness);

        let cell = |h: &Harness<'_, FolieApp>, n: u32| h.get_by_label(&format!("Projecteur 1.{n}")).rect().center().x;
        assert!(cell(&harness, 1) > cell(&harness, 10), "cellule 1 à droite vue de la salle, comme sur l'appareil");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("stage-sunstrip.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("Projecteur 1.3").click();
        harness.run_steps(2);
        assert_eq!(harness.state().console.selection(), [Target { fixture: FixtureId(1), head: Some(2) }], "un clic sur une cellule la sélectionne");
    }

    #[test]
    fn stage_view_shows_beams_and_selects() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Stage,
            placement: Placement::at_size(egui::pos2(1520.0, 40.0), egui::vec2(900.0, 560.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2500.0, 1000.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 4);
        command(&mut harness, "ClearAll");
        command(&mut harness, "Fixture 1 Thru 4 At 100");
        // La MH 6 est une LED RGBW : sans couleur, elle n'éclaire pas. Blanc sur les trois premières.
        command(&mut harness, r#"Fixture 1 Thru 3 Attribute "White" At 100"#);
        command(&mut harness, r#"Fixture 2 Attribute "Tilt" At 75"#);
        command(&mut harness, r#"Fixture 3 Attribute "Pan" At 70"#);
        command(&mut harness, r#"Attribute "Tilt" At 70"#);
        command(&mut harness, r#"Fixture 4 Attribute "Red" At 100"#);
        command(&mut harness, "Clear"); // vide la sélection, garde le programmer
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num1); // ferme le Patch
        settle(&mut harness);

        harness.get_by_label("Vue de la scène");
        for n in 1..=4 {
            harness.get_by_label(&format!("Projecteur {n} · Rush MH 6 Wash {n}"));
        }
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("stage.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("Projecteur 2 · Rush MH 6 Wash 2").click();
        harness.run_steps(2);
        assert_eq!(harness.state().console.selection(), [Target::whole(FixtureId(2))], "un clic sélectionne");

        let described = |text: &'static str| By::new().predicate(move |n| n.description().as_deref() == Some(text));
        harness.get(described("Vue Dessus")).click();
        harness.run_steps(2);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("stage-top.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        // Placer : la carte Position règle le projecteur sélectionné (la 2).
        harness.get_by_label("Placer").click();
        harness.run_steps(2);
        harness.get_by_label("2 · Rush MH 6 Wash 2");
        harness.get_by_role_and_label(Role::SpinButton, "Hauteur").set_value_accesskit(3.0);
        harness.run_steps(2);
        harness.get_by_label("Au sol").click();
        harness.run_steps(2);
        let place = |h: &Harness<'_, FolieApp>, n: u32| h.state().console.show.stage.get(&FixtureId(n)).copied();
        let two = place(&harness, 2).expect("placée");
        assert_eq!((two.y, two.floor), (3.0, true));
        assert!(harness.state().file.dirty, "le plan est enregistré dans le show");

        // À la souris, en vue de dessus : la 3 glisse vers cour, puis Maj-glisser la monte.
        let block = harness.get_by_label("Projecteur 3 · Rush MH 6 Wash 3").rect().center();
        let drag = |h: &mut Harness<'_, FolieApp>, to: egui::Pos2, modifiers: egui::Modifiers| {
            let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers };
            h.hover_at(block);
            h.run_steps(1);
            h.event_modifiers(button(block, true), modifiers);
            h.run_steps(1);
            for i in 1..=6 {
                h.event_modifiers(egui::Event::PointerMoved(block + (to - block) * (i as f32 / 6.0)), modifiers);
                h.run_steps(1);
            }
            h.event_modifiers(button(to, false), modifiers);
            h.run_steps(2);
        };
        let auto_x = crate::stage_ui::auto_x(4, 2); // place de la 3 sur la perche
        drag(&mut harness, block + egui::vec2(120.0, 0.0), egui::Modifiers::NONE);
        let three = place(&harness, 3).expect("placée à la souris");
        assert!(three.x > auto_x + 1.0, "vers cour : {three:?}");
        assert!((three.y - 5.0).abs() < 1e-3, "même hauteur");
        assert_eq!(harness.state().console.selection(), [Target::whole(FixtureId(3))], "le projecteur glissé est sélectionné");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("stage-placing.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.remove_cursor(); // l'infobulle du bloc porte le même nom
        harness.run_steps(2);
        let block = harness.get_all_by_label("Projecteur 3 · Rush MH 6 Wash 3").next().unwrap().rect().center();
        let drag_up = |h: &mut Harness<'_, FolieApp>| {
            let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::SHIFT };
            h.hover_at(block);
            h.run_steps(1);
            h.event_modifiers(button(block, true), egui::Modifiers::SHIFT);
            h.run_steps(1);
            for i in 1..=5 {
                h.event_modifiers(egui::Event::PointerMoved(block - egui::vec2(0.0, 10.0 * i as f32)), egui::Modifiers::SHIFT);
                h.run_steps(1);
            }
            h.event_modifiers(button(block - egui::vec2(0.0, 50.0), false), egui::Modifiers::SHIFT);
            h.run_steps(2);
        };
        drag_up(&mut harness);
        assert!(place(&harness, 3).unwrap().y > 5.2, "Maj-glisser vers le haut : plus haut");

        harness.get_by_label("Replacer sur la perche").click();
        harness.run_steps(2);
        assert!(place(&harness, 3).is_none(), "rendue à la perche");
    }

    #[test]
    fn macros_pool_editor_and_executor() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Macros,
            placement: Placement::at_size(egui::pos2(1520.0, 40.0), egui::vec2(560.0, 520.0)),
            preset_family: None,
        });
        workspace.windows.push(WindowState {
            kind: WindowKind::Executors,
            placement: Placement::at_size(egui::pos2(900.0, 820.0), egui::vec2(1350.0, 700.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2300.0, 1600.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        command(&mut harness, "ClearAll");
        harness.key_press(egui::Key::Escape); // quitte la ligne de commande

        // Store, puis une case libre : la macro 1 est créée et son éditeur s'ouvre.
        harness.key_press(egui::Key::S);
        harness.run_steps(2);
        let in_pool = |n: &egui_kittest::Node<'_>| n.rect().min.x > 1500.0 && n.rect().max.y < 600.0;
        harness.get_all(By::new().role(Role::Button).label("1")).find(in_pool).unwrap().click();
        harness.run_steps(2);
        assert!(harness.state().console.show.macros.contains_key(&1));
        let lines = harness.get_by_role_and_label(Role::MultilineTextInput, "Une commande par ligne · « Wait 2 » attend 2 secondes");
        lines.focus();
        lines.type_text("Fixture 1 Thru 2\nAt 100\nGo Executor 21");
        harness.run_steps(2);
        harness.get_by_label("Ligne 3 : executor invalide : 21 (place 1 à 20, ou page.place)");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("macros.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        // On corrige la dernière ligne, puis Enregistrer.
        for _ in 0..2 {
            harness.key_press(egui::Key::Backspace);
        }
        harness.get_by_role_and_label(Role::MultilineTextInput, "Une commande par ligne · « Wait 2 » attend 2 secondes").type_text("1");
        harness.run_steps(2);
        assert!(harness.query_by_label_contains("Ligne 3").is_none(), "plus d'erreur");
        harness.get_by_label("Enregistrer").click();
        harness.run_steps(2);
        assert_eq!(harness.state().console.show.macros[&1].lines, ["Fixture 1 Thru 2", "At 100", "Go Executor 1"]);

        // Un clic sur la case lance la macro.
        harness.get_all(By::new().role(Role::Button).label("1\nMacro 1")).find(in_pool).unwrap().click();
        settle(&mut harness);
        assert_eq!(output(&harness, 2), 255, "At 100 sur la fixture 1");
        assert!(harness.state().console.selection().len() == 2);

        // L'executor 3 lance la macro : touche verte « Macro ».
        command(&mut harness, "ClearAll");
        command(&mut harness, r#"Label Macro 1 "Ouverture""#);
        harness.key_press(egui::Key::Escape);
        harness.state_mut().console.set_executor_macro(3, Some(1)).unwrap();
        harness.run_steps(2);
        harness.get_by_label("Macro 1"); // sur la carte de l'executor, sous son nom
        harness.get(By::new().predicate(|n| n.description().as_deref() == Some("Lancer la macro 1 « Ouverture »"))).click();
        settle(&mut harness);
        assert_eq!(harness.state().console.selection().len(), 2, "la touche de l'executor a lancé la macro");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("macro-executor.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
    }

    #[test]
    fn transition_bar_shows_delay_without_moving_the_layout() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Executors,
            placement: Placement::at_size(egui::pos2(900.0, 820.0), egui::vec2(1000.0, 700.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2000.0, 1600.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 1);
        command(&mut harness, "Fixture 1 At 100");
        command(&mut harness, "Store Cue 1 Fade 3");
        command(&mut harness, "ClearAll");
        harness.state_mut().console.set_cue_times(folie_show::CueNumber::whole(1), 3.0, 2.0).unwrap();
        settle(&mut harness);

        let go = |h: &Harness<'_, FolieApp>| h.get_all(By::new().role(Role::Button).label("Go")).next().unwrap().rect();
        let before = go(&harness);
        harness.get_all(By::new().role(Role::Button).label("Go")).next().unwrap().click();
        settle(&mut harness);
        let status = harness.state().snapshot.executors[&1].clone();
        assert!(status.in_transition() && status.elapsed < status.delay, "encore dans le délai : {status:?}");
        assert_eq!(go(&harness), before, "la carte ne bouge pas au Go");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("delay.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
    }

    /// Vignettes de gobos : menu des plages (fenêtre Fixtures), gobo en cours à côté du menu,
    /// presets Gobo, et le gobo projeté au sol dans la vue Scène.
    #[test]
    fn gobo_thumbnails_in_fixtures_presets_and_stage() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Fixtures);
        workspace.windows[0].placement = Placement::at_size(egui::pos2(1000.0, 40.0), egui::vec2(560.0, 1000.0));
        workspace.windows.push(WindowState {
            kind: WindowKind::Presets,
            placement: Placement::at_size(egui::pos2(1580.0, 40.0), egui::vec2(600.0, 330.0)),
            preset_family: Some("gobo".into()),
        });
        workspace.windows.push(WindowState {
            kind: WindowKind::Stage,
            placement: Placement::at_size(egui::pos2(1580.0, 400.0), egui::vec2(900.0, 600.0)),
            preset_family: None,
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2500.0, 1080.0));
        let app = harness.state_mut();
        let spot = app.library.get("varytec/hero-spot-230").unwrap().clone();
        let has_images = |p: &folie_fixture::Parameter| p.attribute == folie_fixture::Attribute::Gobo && p.capabilities.iter().any(|c| c.resource.is_some());
        let mode = spot.modes.iter().position(|m| m.parameters.iter().any(has_images)).unwrap();
        let wheel = spot.modes[mode].parameters.iter().find(|p| has_images(p)).unwrap().clone();
        app.console
            .show
            .patch
            .add(folie_fixture::PatchedFixture { id: FixtureId(1), name: "Spot 1".into(), fixture_type: spot, mode, universe: 0, address: 1 })
            .unwrap();
        app.patch_changed();
        let gobos: Vec<&folie_fixture::Capability> = wheel.capabilities.iter().filter(|c| c.resource.is_some()).collect();
        let console = &mut harness.state_mut().console;
        console.execute("Fixture 1 At 100").unwrap();
        for (n, cap) in gobos.iter().take(3).enumerate() {
            console.set_like(&wheel, cap.select_value());
            console.store_preset(FeatureGroup::Gobo, n as u32 + 1, Some(format!("Gobo {}", n + 1))).unwrap();
        }
        // Programmer : le deuxième gobo, projecteur allumé, faisceau vers le sol.
        console.set_like(&wheel, gobos[1].select_value());
        for name in ["Pan", "Tilt"] {
            let p = console.show.patch.fixtures()[0].mode().parameters.iter().find(|p| p.name == name).unwrap().clone();
            console.set_like(&p, 32768);
        }
        settle(&mut harness);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("gobos.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_role_and_label(Role::ComboBox, &wheel.base_name).click();
        harness.run_steps(2);
        harness.get_by_label(&gobos[2].label);
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("gobos-menu.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label(&gobos[2].label).click();
        settle(&mut harness);
        let key = folie_fixture::ParamKey { fixture: FixtureId(1), parameter: wheel_index(&harness, &wheel.name) };
        assert_eq!(harness.state().console.programmer().get(&key), Some(&gobos[2].select_value()));
    }

    fn wheel_index(harness: &Harness<'_, FolieApp>, name: &str) -> usize {
        harness.state().console.show.patch.fixtures()[0].mode().parameters.iter().position(|p| p.name == name).unwrap()
    }

    #[test]
    fn presets_pool_shows_colors_and_states() {
        let mut workspace = test_workspace();
        workspace.windows.retain(|w| w.kind == WindowKind::Patch);
        workspace.windows.push(WindowState {
            kind: WindowKind::Presets,
            placement: Placement::at_size(egui::pos2(1500.0, 40.0), egui::vec2(700.0, 480.0)),
            preset_family: Some("color".into()),
        });
        let mut harness = harness_with(Storage::disabled(), workspace, egui::vec2(2300.0, 1000.0));
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        let console = &mut harness.state_mut().console;
        let parameter = |console: &Console, name: &str| {
            let fixture = console.show.patch.fixtures()[0].clone();
            fixture.mode().parameters.iter().find(|p| p.name == name).unwrap().clone()
        };
        let store = |console: &mut Console, line: &str, color: &str, number: u32, name: &str| {
            console.execute(line).unwrap();
            let p = parameter(console, color);
            console.set_like(&p, u16::MAX);
            console.store_preset(FeatureGroup::Color, number, Some(name.into())).unwrap();
            console.execute("ClearAll").unwrap();
        };
        store(console, "Fixture 1 Thru 2", "Red", 1, "Rouge");
        store(console, "Fixture 1", "Blue", 2, "Bleu");
        store(console, "Fixture 1 Thru 2", "Green", 3, "Vert");
        // « Bleu » joué par l'executor 1, « Vert » dans le programmer, fixture 1 sélectionnée.
        console.execute("Fixture 1").unwrap();
        console.execute("Preset 4.2").unwrap();
        console.execute("Store Cue 1 Fade 0").unwrap();
        console.execute("ClearAll").unwrap();
        console.execute("Go").unwrap();
        console.execute("Fixture 2").unwrap();
        console.execute("Preset 4.3").unwrap();
        settle(&mut harness);
        harness.get_by_label("1\nRouge");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("presets-pool.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
    }

    #[test]
    fn color_picker_sets_the_selection() {
        let mut harness = harness(Storage::disabled());
        patch_with_form(&mut harness, "Martin Rush MH 6 Wash", 2);
        harness.get_by_label("Ambre").click();
        settle(&mut harness);
        let out = |h: &Harness<'_, FolieApp>, ch| h.state().snapshot.output[0].get(ch).unwrap();
        // MH 6 : Red 4, Green 5, Blue 6, White 7 (et 18 à 21 pour la deuxième).
        assert_eq!((out(&harness, 4), out(&harness, 5), out(&harness, 6), out(&harness, 7)), (255, 128, 0, 0));
        assert_eq!(out(&harness, 18), 255, "toute la sélection");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("color-picker.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }

        // Gélatines : nuancier Lee par défaut, recherche, puis Rosco.
        harness.get_by_label("Gélatines").click();
        harness.run_steps(2);
        harness.get_by_label("Lee 201 Full C.T. Blue");
        assert!(harness.query_by_label("Rosco R80 Primary Blue").is_none(), "Lee d'abord");
        harness.get_by_label("Lee 106 Primary Red").click();
        settle(&mut harness);
        assert_eq!((out(&harness, 4), out(&harness, 5), out(&harness, 6)), (240, 0, 0));
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            let path = std::path::Path::new(&dir).join("gelatines.png");
            harness.render().expect("rendu").save(&path).expect("écriture de l'image");
        }
        harness.get_by_label("Rosco").click();
        harness.run_steps(2);
        harness.get_by_role_and_label(Role::TextInput, "Chercher").focus();
        harness.run_steps(1);
        harness.get_by_role_and_label(Role::TextInput, "Chercher").type_text("r80");
        harness.run_steps(2);
        assert!(harness.query_by_label("Rosco R83 Medium Blue").is_none(), "filtré");
        harness.get_by_label("Rosco R80 Primary Blue").click();
        settle(&mut harness);
        assert_eq!((out(&harness, 4), out(&harness, 5), out(&harness, 6)), (0, 80, 255));
    }
}