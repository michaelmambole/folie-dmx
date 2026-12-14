//! Captures d'écran du manuel utilisateur (`docs/manuel/`).
//!
//! Un show de démonstration est construit (trads, lyres, PAR LED, barre de LED, groupes,
//! presets, séquence avec Follow et Wait, chenillard, effet, son, macro), puis chaque
//! fenêtre utile est ouverte seule et enregistrée en PNG.
//!
//! ```text
//! FOLIE_MANUAL_CAPTURES=docs/manuel/captures cargo test -p folie-app manual_captures -- --ignored
//! ```
//!
//! (ou `scripts/manuel.sh`, qui fait aussi le PDF). Rien ne s'affiche à l'écran : tout est
//! dessiné hors écran par egui_kittest, avec une sortie DMX virtuelle.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{By, Queryable};
use folie_fixture::{FixtureId, PatchedFixture};
use folie_show::media::Marker;
use folie_show::{Macro, StagePlace};

use super::FolieApp;
use super::windows::{WindowsState, viewport_id};
use crate::storage::{ArtNetRoute, Storage};
use crate::workspace::{Placement, WindowKind, WindowState, Workspace};

/// Taille de l'écran simulé, en points.
const SCREEN: egui::Vec2 = egui::vec2(1500.0, 940.0);
/// Images en Retina : lisibles une fois imprimées.
const SCALE: f32 = 2.0;
/// Coin des fenêtres capturées.
const CORNER: egui::Pos2 = egui::pos2(16.0, 50.0);

/// Fiche d'un gradateur un canal, pour les projecteurs traditionnels : absente de la
/// bibliothèque livrée, elle est rangée dans la bibliothèque personnelle de la démo.
const DIMMER: &str = r#"{
  "name": "Gradateur",
  "categories": ["Dimmer"],
  "availableChannels": {
    "Intensité": { "capability": { "type": "Intensity" } }
  },
  "modes": [{ "name": "1 canal", "channels": ["Intensité"] }]
}"#;

/// Fenêtre principale seule, plus petite : lisible une fois imprimée.
const MAIN: egui::Vec2 = egui::vec2(1080.0, 700.0);

struct Capture {
    harness: Harness<'static, FolieApp>,
    out: PathBuf,
    /// Taille actuelle de l'écran simulé.
    size: egui::Vec2,
}

impl Capture {
    fn new(storage: Storage, out: &Path) -> Self {
        let mut harness = Harness::builder().with_size(SCREEN).with_pixels_per_point(SCALE).build_eframe(move |cc| {
            let mut app = FolieApp::new(cc, storage);
            app.windows = WindowsState::new(Some(Workspace::default()), Default::default());
            // Adresse réseau fixe sur les images, pas celle de la machine qui les produit.
            app.addresses = crate::network::AddressCache::fixed(vec![crate::network::LocalAddress {
                ip: [192, 168, 1, 20].into(),
                interface: "en0".into(),
                label: "Wi-Fi".into(),
            }]);
            app
        });
        harness.run_steps(2);
        Self { harness, out: out.to_path_buf(), size: SCREEN }
    }

    fn app(&mut self) -> &mut FolieApp {
        self.harness.state_mut()
    }

    /// Laisse le moteur exécuter les commandes, puis redessine.
    fn settle(&mut self) {
        self.harness.run_steps(2);
        std::thread::sleep(Duration::from_millis(60));
        self.harness.run_steps(3);
    }

    /// Une ligne de commande, comme tapée au clavier, avec son résultat vérifié.
    fn command(&mut self, line: &str) {
        let result = self.harness.state_mut().console.execute(line);
        if let Err(err) = &result {
            panic!("{line} : {err}");
        }
        self.harness.state_mut().command_line.report(result);
        self.harness.state_mut().mark_dirty();
        self.settle();
    }

    /// Tape la commande dans la ligne `Folie>` (pour la montrer sur l'image).
    fn type_command(&mut self, line: &str) {
        let input = self.harness.get_by_role_and_label(Role::TextInput, "Commande");
        input.focus();
        input.type_text(line);
        self.harness.run_steps(2);
    }

    /// Une seule fenêtre ouverte, en haut à gauche, à cette taille.
    fn only(&mut self, kind: WindowKind, size: egui::Vec2) {
        let workspace = Workspace {
            main: Placement::default(),
            windows: vec![WindowState { kind, placement: Placement::at_size(CORNER, size), preset_family: None }],
            closed: Default::default(),
        };
        self.app().windows = WindowsState::new(Some(workspace), Default::default());
        self.park_mouse();
        self.settle();
    }

    fn no_window(&mut self) {
        self.app().windows = WindowsState::new(Some(Workspace::default()), Default::default());
        self.park_mouse();
        self.settle();
    }

    /// La souris dans un coin vide de la barre d'état : ni curseur ni bulle sur l'image.
    fn park_mouse(&mut self) {
        self.harness.hover_at(egui::pos2(4.0, self.size.y - 4.0));
        self.harness.run_steps(1);
    }

    fn save(&mut self, name: &str, rect: egui::Rect) {
        let image = self.harness.render().expect("rendu");
        let rect = rect.intersect(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size));
        let (x, y) = ((rect.min.x * SCALE).round() as u32, (rect.min.y * SCALE).round() as u32);
        let (w, h) = ((rect.width() * SCALE).round() as u32, (rect.height() * SCALE).round() as u32);
        let cropped = image::imageops::crop_imm(&image, x, y, w, h).to_image();
        cropped.save(self.out.join(format!("{name}.png"))).expect("écriture de l'image");
    }

    fn save_screen(&mut self, name: &str) {
        self.save(name, egui::Rect::from_min_size(egui::Pos2::ZERO, self.size));
    }

    /// Change la taille de l'écran simulé.
    fn resize(&mut self, size: egui::Vec2) {
        self.size = size;
        self.harness.set_size(size);
        self.settle();
    }

    /// La fenêtre de ce type, telle qu'elle est à l'écran.
    fn save_window(&mut self, name: &str, kind: WindowKind) {
        let id = egui::Id::unique(viewport_id(kind));
        let rect = self.harness.ctx.memory(|m| m.area_rect(id)).expect("fenêtre affichée");
        self.save(name, rect.expand(1.0));
    }

    /// Le menu, la boîte ou la fenêtre au premier plan.
    fn save_top(&mut self, name: &str, order: egui::Order) {
        let rect = self
            .harness
            .ctx
            .memory(|m| m.areas().top_layer_id(order).and_then(|layer| m.area_rect(layer.id)))
            .expect("rien au premier plan");
        self.save(name, rect.expand(2.0));
    }

    /// Tous les menus ouverts (un menu et son sous-menu), ensemble.
    fn save_menus(&mut self, name: &str) {
        let rect = self.harness.ctx.memory(|m| {
            m.areas()
                .visible_layer_ids()
                .into_iter()
                .filter(|layer| layer.order == egui::Order::Foreground)
                .filter_map(|layer| m.area_rect(layer.id))
                .reduce(|a, b| a.union(b))
        });
        self.save(name, rect.expect("aucun menu ouvert").expand(2.0));
    }

    /// La barre du haut, sur toute la largeur.
    /// La barre du haut entière : dans une fenêtre étroite, les touches de jeu passent sur
    /// une seconde ligne, qu'il faut garder aussi.
    fn save_top_bar(&mut self, name: &str) {
        let keys = self.harness.get_all_by_label("STORE").next().map(|n| n.rect().max.y + 8.0);
        let height = keys.unwrap_or(46.0).max(46.0);
        self.save(name, egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(self.size.x, height)));
    }

    fn click(&mut self, label: &str) {
        self.harness.get_by_label(label).click();
        self.harness.run_steps(3);
    }

    fn patch(&mut self, key: &str, mode: usize, ids: std::ops::RangeInclusive<u32>, name: &str, universe: usize, first: u16) {
        let app = self.app();
        let fixture_type: Arc<folie_fixture::FixtureType> =
            app.library.get(key).unwrap_or_else(|| panic!("fiche {key} absente")).clone();
        let footprint = fixture_type.modes[mode].footprint;
        for (i, id) in ids.enumerate() {
            let fixture = PatchedFixture {
                id: FixtureId(id),
                name: format!("{name} {}", i + 1),
                fixture_type: fixture_type.clone(),
                mode,
                universe,
                address: first + i as u16 * footprint,
            };
            app.console.show.patch.add(fixture).expect("patch");
        }
        app.patch_changed();
        app.mark_dirty();
    }

    /// Attend qu'un son soit chargé (décodage en arrière-plan).
    fn wait_for_sound(&mut self, number: u32) {
        let start = Instant::now();
        loop {
            self.harness.run_steps(1);
            let app = self.harness.state();
            if matches!(app.playback.clip(&app.console.show.sounds[&number]), Some(crate::playback_sound::ClipState::Ready { .. })) {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "chargement du son trop long");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Un son de démonstration : une ambiance qui monte, des pulsations, puis une fin douce.
fn write_demo_wav(path: &Path, seconds: f32) {
    let rate = 44_100u32;
    let count = (rate as f32 * seconds) as u32;
    let data_len = count * 2;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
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
    let mut noise = 12345u32;
    for i in 0..count {
        let t = i as f32 / rate as f32;
        noise = noise.wrapping_mul(1_103_515_245).wrapping_add(12345);
        let n = (noise >> 16) as f32 / 32768.0 - 1.0;
        let swell = (t / seconds * std::f32::consts::PI).sin().powf(0.7);
        let beat = if t > seconds * 0.3 && t < seconds * 0.8 { (-((t * 2.0).fract()) * 6.0).exp() } else { 0.0 };
        let tone = (t * 110.0 * std::f32::consts::TAU).sin() * 0.3 + (t * 165.0 * std::f32::consts::TAU).sin() * 0.2;
        let s = (tone * swell * 0.6 + n * 0.15 * swell + n * beat * 0.7).clamp(-1.0, 1.0);
        wav.extend(((s * 26_000.0) as i16).to_le_bytes());
    }
    std::fs::write(path, wav).unwrap();
}

#[test]
#[ignore = "produit les captures du manuel : FOLIE_MANUAL_CAPTURES=<dossier>"]
fn manual_captures() {
    let Some(out) = std::env::var_os("FOLIE_MANUAL_CAPTURES") else {
        panic!("FOLIE_MANUAL_CAPTURES=<dossier> attendu");
    };
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).expect("dossier des captures");
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("donnees");
    std::fs::create_dir_all(data.join("library/generique")).unwrap();
    std::fs::write(data.join("library/generique/gradateur.json"), DIMMER).unwrap();
    std::fs::write(data.join("library/manufacturers.json"), r#"{ "generique": { "name": "Générique" } }"#).unwrap();

    let mut c = Capture::new(Storage::at(&data), &out);

    // --- Logo, pour la couverture -------------------------------------------------
    let icon = crate::brand::icon(512);
    image::RgbaImage::from_raw(icon.width, icon.height, icon.rgba).unwrap().save(out.join("icone.png")).unwrap();

    // --- Premier lancement ------------------------------------------------------------
    c.resize(MAIN);
    c.no_window();
    c.save_screen("accueil");
    c.resize(SCREEN);

    // --- Patch de la démo --------------------------------------------------------------
    // 6 trads (gradateurs), 4 lyres LEDBeam, 4 PAR LED SupraKolor, une barre Sunstrip en univers 2.
    c.patch("generique/gradateur", 0, 1..=4, "Face", 0, 1);
    c.patch("generique/gradateur", 0, 5..=6, "Contre", 0, 5);
    c.patch("robe/robin-ledbeam-350", 1, 11..=14, "Lyre", 0, 101);
    c.patch("starway/suprakolor-hd", 0, 21..=24, "PAR", 0, 201);
    c.patch("showtec/sunstrip-active-mkii", 3, 31..=31, "Barre", 1, 1);
    {
        let app = c.app();
        let next = app.console.show.patch.next_free_id().0;
        app.fixtures_view.form.first_id = next;
    }

    // Groupes.
    c.command("ClearAll");
    for (selection, line) in [
        ("Fixture 1 Thru 4", r#"Store Group 1 "Face""#),
        ("Fixture 5 Thru 6", r#"Store Group 2 "Contres""#),
        ("Fixture 11 Thru 14", r#"Store Group 3 "Lyres""#),
        ("Fixture 21 Thru 24", r#"Store Group 4 "PAR LED""#),
        ("Fixture 31", r#"Store Group 5 "Barre""#),
        ("Group 1 + Group 2 + Group 3 + Group 4", r#"Store Group 6 "Tout""#),
    ] {
        c.command(selection);
        c.command(line);
        c.command("ClearAll");
    }

    // Presets : position, couleurs, intensité.
    c.command(r#"Group 3 Attribute "Pan" At 50"#);
    c.command(r#"Attribute "Tilt" At 30"#);
    c.command(r#"Store Preset 2.1 "Centre""#);
    c.command("ClearAll");
    c.command(r#"Group 3 Attribute "Pan" At 35"#);
    c.command(r#"Attribute "Tilt" At 60"#);
    c.command(r#"Store Preset 2.2 "Public""#);
    c.command("ClearAll");
    for (number, name, (r, g, b)) in [(1, "Rouge", (100, 0, 0)), (2, "Bleu", (0, 10, 100)), (3, "Ambre", (100, 55, 0)), (4, "Blanc", (100, 100, 100))] {
        c.command("Group 3 + Group 4");
        c.command(&format!(r#"Attribute "Red" At {r}"#));
        c.command(&format!(r#"Attribute "Green" At {g}"#));
        c.command(&format!(r#"Attribute "Blue" At {b}"#));
        c.command(&format!(r#"Store Preset 4.{number} "{name}""#));
        c.command("ClearAll");
    }
    c.command("Group 6 At 100");
    c.command(r#"Store Preset 1.1 "Plein feu""#);
    c.command("ClearAll");

    // Séquence du spectacle, executor 1 : Go, Follow, Wait.
    c.command("Executor 1");
    c.command("Group 1 At 40");
    c.command(r#"Store Cue 1 Fade 3 "Entrée public""#);
    c.command("Group 1 At 0");
    c.command(r#"Store Cue 2 Fade 2 "Noir salle""#);
    c.command("ClearAll");
    c.command("Group 1 At 80");
    c.command("Group 2 At 60");
    c.command("Group 4 At 70");
    c.command("Preset 4.3");
    c.command(r#"Store Cue 3 Fade 4 "Ouverture""#);
    c.command("ClearAll");
    c.command("Group 3 At 100");
    c.command("Preset 2.1");
    c.command("Preset 4.2");
    c.command(r#"Store Cue 4 Fade 2 "Lyres""#);
    c.command("ClearAll");
    c.command("Group 1 At 30");
    c.command("Group 4");
    c.command("Preset 4.1");
    c.command(r#"Store Cue 5 Fade 3 "Rouge""#);
    c.command("ClearAll");
    c.command("Group 6 At 0");
    c.command(r#"Store Cue 6 Fade 5 "Final""#);
    c.command("ClearAll");
    c.command("Cue 4 Follow");
    c.command("Cue 5 Wait 10");

    // Chenillard sur l'executor 2 : chaque PAR à son tour.
    for fixture in 21..=24 {
        c.command(&format!("Fixture {fixture} At 100"));
        c.command("Preset 4.1");
        c.command("Store Executor 2");
        c.command("ClearAll");
    }
    {
        let app = c.app();
        let mut options = app.console.show.executors[&2].options;
        options.chaser = true;
        options.chaser_settings.bpm = 120.0;
        options.color = Some([229, 72, 77]);
        app.console.set_executor_options(2, options).unwrap();
        let mut options = app.console.show.executors[&1].options;
        options.color = Some([76, 175, 80]);
        app.console.set_executor_options(1, options).unwrap();
    }

    // Effet Cercle sur les lyres, executor 3.
    c.command("Group 3 At 80");
    c.command("Preset 4.4");
    c.command("Effect 4");
    c.command("Store Executor 3");
    c.command("ClearAll");
    // Les contres en Flash, executor 11 (place à bouton).
    c.command("Group 2 At 100");
    c.command("Store Executor 11");
    c.command("ClearAll");
    c.app().console.set_executor_mode(11, folie_show::ExecutorMode::Flash).unwrap();
    // Le cercle des lyres : un fader Vitesse à côté du Master, sur la place 4.
    let wide = folie_show::ExecutorOptions { extra_faders: [Some(folie_show::FaderFunction::Speed), None], ..Default::default() };
    c.app().console.set_executor_options(3, wide).unwrap();
    for (sequence, name) in [(1, "Spectacle"), (2, "Chenillard PAR"), (3, "Cercle lyres"), (4, "Contres")] {
        if let Some(s) = c.app().console.show.sequences.get_mut(&sequence) {
            s.name = name.into();
        }
    }
    c.app().console.show.pages.insert(1, "Acte 1".into());

    // Macro 1 : mise en place, sur la place 12.
    c.command(r#"Store Macro 1 "Mise en place""#);
    c.app().console.show.macros.insert(1, Macro {
        name: "Mise en place".into(),
        lines: vec!["Off All".into(), "Group 6 At 50".into(), "Wait 2".into(), "Group 6 At 0".into()],
    });
    c.app().console.set_executor_macro(12, Some(1)).unwrap();

    // Places sur scène : les lyres sur la perche du fond, les PAR au sol.
    for (i, fixture) in (11..=14).enumerate() {
        let place = StagePlace { x: -3.0 + 2.0 * i as f32, y: 6.0, z: -2.0, floor: false };
        c.app().console.set_stage_place(FixtureId(fixture), place).unwrap();
    }
    for (i, fixture) in (21..=24).enumerate() {
        let place = StagePlace { x: -4.5 + 3.0 * i as f32, y: 0.0, z: -3.0, floor: true };
        c.app().console.set_stage_place(FixtureId(fixture), place).unwrap();
    }

    // Un son, lancé par la cue 1, avec deux marqueurs.
    let wav = dir.path().join("Ambiance entrée.wav");
    write_demo_wav(&wav, 24.0);
    assert_eq!(c.app().import_sounds(std::slice::from_ref(&wav)), Some(1));
    c.wait_for_sound(1);
    {
        let sound = c.app().console.show.sounds.get_mut(&1).unwrap();
        sound.fade_in = 2.0;
        sound.fade_out = 3.0;
        sound.markers = vec![
            Marker { time: 7.5, name: "Entrée des danseurs".into(), command: "Go Executor 1".into() },
            Marker { time: 19.0, name: "Fin".into(), command: "Off Executor 2".into() },
        ];
        let cues = &mut c.app().console.show.sequences.get_mut(&1).unwrap().cues;
        if let Some(cue) = cues.values_mut().next() {
            cue.command = "Sound 1".into();
        }
    }
    c.app().console.sync_playback();

    // Enregistré sous « Démo » : nom dans la barre du haut, copie de secours.
    let show = dir.path().join("Démo.folie");
    assert!(c.app().save_to(&show), "enregistrement du show");
    c.settle();

    // --- Fenêtre principale --------------------------------------------------------
    c.command("Executor 1");
    c.resize(MAIN);
    c.no_window();
    c.save_screen("accueil-patche");
    c.command("Group 3");
    c.command("At 80 Delay 0 Thru 0.6");
    c.command("Preset 4.2");
    c.command("Preset 2.1");
    c.type_command("Group 3 At 80");
    c.park_mouse();
    c.harness.run_steps(2);
    c.save_screen("programmer");
    // La frise des temps, dépliée, en cascade depuis le centre.
    c.click("TEMPS");
    c.click("Depuis le centre");
    c.park_mouse();
    c.harness.run_steps(2);
    c.save_screen("frise-temps");
    // La forme choisie dans la frise est le Fan commun : retour au linéaire pour la suite.
    c.click("Linéaire");
    c.click("TEMPS");
    c.harness.key_press(egui::Key::Escape);
    c.save_top_bar("barre-du-haut");

    // Menu Fichier, menu Fenêtres.
    c.click("Fichier");
    c.save_top("menu-fichier", egui::Order::Foreground);
    c.harness.key_press(egui::Key::Escape);
    c.settle();
    c.click("Fenêtres");
    c.save_top("menu-fenetres", egui::Order::Foreground);
    c.harness.key_press(egui::Key::Escape);
    c.settle();

    // Blind et Highlight.
    c.command("Blind");
    c.save_top_bar("barre-blind");
    c.command("Blind Off");
    c.command("Highlight");
    c.save_top_bar("barre-highlight");
    c.command("Highlight Off");
    c.command("ClearAll");

    c.resize(SCREEN);

    // --- Patch et fiches ------------------------------------------------------------
    c.only(WindowKind::Patch, egui::vec2(820.0, 860.0));
    c.save_window("patch", WindowKind::Patch);
    c.only(WindowKind::Fixtures, egui::vec2(980.0, 520.0));
    c.command("Group 3 + Group 4");
    c.save_window("fixtures", WindowKind::Fixtures);
    c.command("ClearAll");
    {
        let app = c.app();
        app.fixture_editor.open(&app.library, "generique/gradateur").expect("fiche du gradateur");
    }
    c.only(WindowKind::FixtureEditor, egui::vec2(1100.0, 640.0));
    c.save_window("editeur-fiches", WindowKind::FixtureEditor);

    // --- Pools ----------------------------------------------------------------------
    c.only(WindowKind::Groups, egui::vec2(560.0, 300.0));
    c.save_window("groupes", WindowKind::Groups);
    c.only(WindowKind::Presets, egui::vec2(560.0, 360.0));
    c.click("4 Couleur");
    c.park_mouse();
    c.harness.run_steps(2);
    c.save_window("presets", WindowKind::Presets);

    // --- Effets ---------------------------------------------------------------------
    c.command("Group 3 At 80");
    c.command("Effect 4");
    c.only(WindowKind::Effects, egui::vec2(640.0, 700.0));
    c.save_window("effets", WindowKind::Effects);
    c.command("ClearAll");
    // Effet à pas : le modèle « Pas couleurs » sur les lyres.
    c.command("Group 3 At 80");
    c.command("Effect 8");
    c.park_mouse();
    c.harness.run_steps(2);
    c.save_window("effets-pas", WindowKind::Effects);
    c.command("ClearAll");

    // --- Cues et executors ------------------------------------------------------
    c.command("Executor 1");
    c.command("Goto Cue 3");
    c.command("Go Executor 2");
    c.command("Go Executor 3");
    c.command("Go");
    // Cue 4 en Follow : elle part à la fin du fondu de la 3 ; la 5 attend ses 6 s.
    std::thread::sleep(Duration::from_millis(4500));
    c.settle();
    c.only(WindowKind::Cues, egui::vec2(900.0, 560.0));
    c.save_window("cues", WindowKind::Cues);
    c.only(WindowKind::Executors, egui::vec2(1460.0, 760.0));
    c.save_window("executors", WindowKind::Executors);
    // Menu d'options de l'executor 2 (clic droit sur son numéro).
    c.harness
        .get_all(By::new().role(Role::Button).label("2"))
        .find(|n| n.rect().min.y > 100.0 && n.rect().min.y < 200.0)
        .expect("numéro de l'executor 2")
        .click_secondary();
    c.harness.run_steps(3);
    c.park_mouse();
    c.save_top("executor-options", egui::Order::Foreground);
    c.harness.key_press(egui::Key::Escape);
    c.settle();
    c.only(WindowKind::Tracking, egui::vec2(1000.0, 520.0));
    c.save_window("tracking", WindowKind::Tracking);

    // Sortie DMX : Art-Net sur deux univers (vers cette machine), faders de l'univers 1.
    {
        let app = c.app();
        app.artnet.enabled = true;
        app.artnet.destination = "127.0.0.1".into();
        app.artnet.routes.insert(1, ArtNetRoute { port_address: 1, destination: String::new(), enabled: true, guest: true });
        app.artnet_changed();
    }
    c.only(WindowKind::Output, egui::vec2(1160.0, 860.0));
    c.save_window("sortie-dmx", WindowKind::Output);
    c.harness.get_by_label("Cue suivante").click();
    c.park_mouse();
    c.settle();
    c.save_window("faders-cue-suivante", WindowKind::Output);
    c.harness.get_by_label("Cue suivante").click();
    c.settle();

    // Menu des interfaces (pastille de sortie).
    c.no_window();
    c.click("Virtuelle");
    c.save_top("menu-interfaces", egui::Order::Foreground);
    c.harness.key_press(egui::Key::Escape);
    c.settle();

    // --- Scène, macros ----------------------------------------------------------------
    c.only(WindowKind::Stage, egui::vec2(1000.0, 620.0));
    c.save_window("scene", WindowKind::Stage);
    c.only(WindowKind::Macros, egui::vec2(700.0, 420.0));
    let window = c.harness.ctx.memory(|m| m.area_rect(egui::Id::unique(viewport_id(WindowKind::Macros)))).unwrap();
    c.harness
        .get_all(By::new().label_contains("Mise en place"))
        .find(|n| window.contains(n.rect().center()))
        .expect("macro 1")
        .click_secondary();
    c.harness.run_steps(3);
    c.click("Modifier les lignes");
    c.park_mouse();
    c.harness.run_steps(3);
    c.save_window("macros", WindowKind::Macros);

    // --- Sons ---------------------------------------------------------------------
    c.app().sounds_view.selected = Some(1);
    c.only(WindowKind::Sounds, egui::vec2(1200.0, 640.0));
    c.save_window("sons", WindowKind::Sounds);
    c.only(WindowKind::Sound, egui::vec2(560.0, 620.0));
    c.save_window("reaction-son", WindowKind::Sound);

    // --- Vidéos : une mire en clip, projetée sur un vidéoprojecteur simulé -----------
    if let Some(ffmpeg) = folie_video::tools::tool("ffmpeg") {
        let dir = tempfile::tempdir().expect("dossier temporaire");
        let path = dir.path().join("Ouverture.mp4");
        let made = folie_video::tools::command(&ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "smptehdbars=size=1280x720:rate=25:duration=30"])
            .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
            .arg(&path)
            .status()
            .is_ok_and(|s| s.success());
        if made {
            let app = c.app();
            app.video.set_displays(vec![
                crate::screens::Display {
                    name: "Écran intégré".into(),
                    rect: egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1512.0, 982.0)),
                    pixels: (3024, 1964),
                    primary: true,
                },
                crate::screens::Display {
                    name: "Epson EB-W49".into(),
                    rect: egui::Rect::from_min_size(egui::pos2(1512.0, 0.0), egui::vec2(1280.0, 800.0)),
                    pixels: (1280, 800),
                    primary: false,
                },
            ]);
            app.video.display = "Epson EB-W49".into();
            let number = app.import_videos(std::slice::from_ref(&path)).expect("clip importé");
            let video = app.console.show.videos.get_mut(&number).expect("clip");
            video.fade_in = 2.0;
            video.fade_out = 3.0;
            video.markers.push(Marker { time: 12.0, name: "Lumière".into(), command: "Go Executor 1".into() });
            c.only(WindowKind::Videos, egui::vec2(1180.0, 470.0));
            for _ in 0..200 {
                c.harness.run_steps(1);
                if c.harness.query_by_label_contains("1280 × 720").is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            let _ = c.app().console.execute(&format!("Video {number}"));
            let started = Instant::now();
            while started.elapsed() < Duration::from_millis(2500) {
                c.harness.run_steps(1);
                std::thread::sleep(Duration::from_millis(20));
            }
            c.settle();
            c.save_window("videos", WindowKind::Videos);
            let app = c.app();
            let _ = app.console.execute("Video Off");
            app.video.display.clear();
            // Le fichier du clip disparaît avec le dossier temporaire : hors du show.
            app.console.show.videos.clear();
            c.settle();
        }
    }

    // --- MIDI -----------------------------------------------------------------------
    {
        let app = c.app();
        app.midi_settings.inputs = vec!["Minilab3 MIDI".into()];
        app.midi_settings.enabled = true;
        app.midi_changed();
    }
    c.only(WindowKind::Midi, egui::vec2(720.0, 820.0));
    c.harness.get_by_role_and_label(Role::ComboBox, "Profil").click();
    c.harness.run_steps(2);
    c.harness.get_by_label("Arturia MiniLab 3").click();
    c.park_mouse();
    c.settle();
    c.save_window("midi", WindowKind::Midi);

    // --- Télécommande et OSC ------------------------------------------------------------
    c.no_window();
    c.app().remote_settings.port = 0;
    c.click("Télécommande");
    c.click("Activer la télécommande");
    c.settle();
    c.save_top("telecommande", egui::Order::Foreground);
    c.harness.key_press(egui::Key::Escape);
    c.settle();

    // --- Aide, copies de secours, à propos --------------------------------------------
    assert!(c.app().save_to(&show));
    c.settle();
    c.click("Fichier");
    c.harness.get_by_label("Copies de secours").hover();
    c.harness.run_steps(3);
    c.save_menus("copies-de-secours");
    c.harness.key_press(egui::Key::Escape);
    c.settle();
    c.app().help.open = true;
    c.park_mouse();
    c.settle();
    c.save_top("aide", egui::Order::Middle);
    c.app().help.open = false;
    c.settle();
}
