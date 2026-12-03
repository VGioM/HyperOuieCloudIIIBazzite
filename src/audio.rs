//! Partie son : réglages enregistrés, chaîne d'effets PipeWire (égaliseur,
//! son 3D, micro filtré) lancée par un service systemd utilisateur, et
//! réglage en direct de l'égaliseur sans couper le son.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Command;

/// Fréquences des 10 bandes de l'égaliseur (Hz).
pub const BANDS: [u32; 10] = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
pub const EQ_MAX: f32 = 12.0;

pub const SINK: &str = "hyperouie_casque";
pub const SOURCE: &str = "hyperouie_micro";
pub const SERVICE: &str = "hyperouie.service";
/// Fichier udev installé (avec mot de passe) pour le retour micro et le
/// démarrage/arrêt automatique au branchement du casque.
pub const UDEV_RULE: &str = "/etc/udev/rules.d/70-hyperouie-casque.rules";
/// Alias systemd du casque branché (posé par la règle udev).
pub const DEVICE_UNIT: &str = "sys-hyperouie-casque.device";

/// Produits HyperX Cloud III connus (vendeur 03f0).
pub const PRODUCTS: [&str; 3] = ["0ace", "089d", "03cc"];

/// Préréglages : (nom, explication, gains en dB).
pub const PRESETS: [(&str, &str, [f32; 10]); 6] = [
    ("Neutre", "Le son d'origine du casque.", [0.0; 10]),
    ("Jeux", "Pas, rechargements et détails mieux entendus ; basses calmées.", [-4.0, -3.0, -2.0, -1.0, 0.0, 1.0, 3.0, 4.0, 3.0, 1.0]),
    ("Basses", "Plus de profondeur pour l'action et les explosions.", [6.0, 5.0, 4.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Films", "Basses présentes et dialogues clairs.", [4.0, 3.0, 2.0, 0.0, -1.0, 0.0, 2.0, 2.0, 2.0, 1.0]),
    ("Musique", "Courbe en V douce, vivante sans fatiguer.", [3.0, 2.0, 1.0, 0.0, -1.0, 0.0, 1.0, 2.0, 2.0, 2.0]),
    ("Voix", "Discussions et vidéos : les voix passent devant.", [-3.0, -2.0, -1.0, 0.0, 1.0, 3.0, 3.0, 2.0, 0.0, -1.0]),
];

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    /// Nom du préréglage, ou « Perso » après un réglage fin.
    pub preset: String,
    pub eq: [f32; 10],
    pub spatial: bool,
    pub noise: bool,
    pub agc: bool,
    pub sidetone: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { enabled: false, preset: "Neutre".into(), eq: [0.0; 10], spatial: false, noise: true, agc: false, sidetone: false }
    }
}

impl Settings {
    pub fn mic_filter(&self) -> bool { self.noise || self.agc }
}

fn home() -> PathBuf { PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into())) }
pub fn config_dir() -> PathBuf { home().join(".config/HyperOuie") }
fn settings_path() -> PathBuf { config_dir().join("reglages.json") }
fn conf_path() -> PathBuf { config_dir().join("hyperouie-pipewire.conf") }
fn sofa_path() -> PathBuf { home().join(".local/share/HyperOuie/kemar.sofa") }
fn unit_path() -> PathBuf { home().join(".config/systemd/user").join(SERVICE) }

pub fn load() -> Settings {
    std::fs::read_to_string(settings_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save(s: &Settings) {
    let _ = std::fs::create_dir_all(config_dir());
    if let Ok(j) = serde_json::to_string_pretty(s) { let _ = std::fs::write(settings_path(), j); }
}

// ---------------------------------------------------------------- appareils

#[derive(Clone, Default, Debug)]
pub struct Devices {
    /// Sortie et micro du casque (noms PipeWire), s'il est branché.
    pub sink: Option<String>,
    pub source: Option<String>,
    pub ouie_sink: bool,
    pub ouie_source: bool,
    pub default_sink: String,
    pub service_failed: bool,
    pub rule_installed: bool,
}

impl Devices {
    pub fn plugged(&self) -> bool { self.sink.is_some() }
}

fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let o = Command::new(cmd).args(args).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

fn is_hyperx(name: &str) -> bool { name.contains("HyperX_Cloud_III") || name.contains("HyperX_Cloud_3") }

pub fn scan() -> Devices {
    let names = |kind: &str| -> Vec<String> {
        run("pactl", &["list", "short", kind]).unwrap_or_default().lines()
            .filter_map(|l| l.split('\t').nth(1).map(str::to_string)).collect()
    };
    let sinks = names("sinks");
    let sources = names("sources");
    Devices {
        sink: sinks.iter().find(|n| is_hyperx(n)).cloned(),
        source: sources.iter().find(|n| is_hyperx(n) && !n.ends_with(".monitor")).cloned(),
        ouie_sink: sinks.iter().any(|n| n == SINK),
        ouie_source: sources.iter().any(|n| n == SOURCE),
        default_sink: run("pactl", &["get-default-sink"]).unwrap_or_default().trim().to_string(),
        rule_installed: std::path::Path::new(UDEV_RULE).exists(),
        service_failed: run("systemctl", &["--user", "is-failed", SERVICE]).is_some_and(|s| s.trim() == "failed"),
    }
}

// ---------------------------------------------------------------- chaîne d'effets

/// Gain de pré-amplification (linéaire) qui évite la saturation quand
/// l'égaliseur monte des bandes.
pub fn preamp(eq: &[f32; 10]) -> f32 {
    let top = eq.iter().cloned().fold(0.0_f32, f32::max);
    10f32.powf(-top / 20.0)
}

/// Voies placées en 3D (côtés et arrière) : nom et angle autour de la tête
/// (degrés, 0 = devant, sens anti-horaire). Les voies avant, centre et caisson
/// restent sans filtre 3D : un son stéréo (vidéo, musique) n'est pas coloré.
const SURROUND_3D: [(&str, f32); 4] = [("RL", 150.0), ("RR", 210.0), ("SL", 90.0), ("SR", 270.0)];
/// Voies sans filtre 3D : (nom, gain vers l'oreille gauche, vers la droite).
const SURROUND_DRY: [(&str, f32, f32); 4] = [("FL", 1.0, 0.0), ("FR", 0.0, 1.0), ("FC", 0.707, 0.707), ("LFE", 0.5, 0.5)];
/// Correction de tonalité du filtre 3D (oreille de mannequin MIT KEMAR,
/// mesurée : basses −9 dB, +10 dB vers 2–4 kHz).
const HRTF_FIX: [(&str, u32, f32, f32); 3] = [("bq_lowshelf", 150, 0.7, 7.0), ("bq_peaking", 2800, 0.8, -8.0), ("bq_peaking", 8000, 1.4, -2.0)];

pub fn build_conf(s: &Settings, sink: &str, source: Option<&str>, sofa: &str) -> String {
    let mut nodes = Vec::new();
    let mut links = Vec::new();
    let inputs: Vec<String>;
    let pre = preamp(&s.eq);
    let mut heads = ["".to_string(), "".to_string()];
    if s.spatial {
        for (c, az) in SURROUND_3D {
            nodes.push(format!(
                r#"{{ type = sofa label = spatializer name = sp_{c} config = {{ filename = "{sofa}" }} control = {{ "Azimuth" = {az:.1} "Elevation" = 0.0 "Radius" = 2.0 }} }}"#));
        }
        for (c, _, _) in SURROUND_DRY {
            nodes.push(format!(r#"{{ type = builtin label = copy name = cp_{c} }}"#));
        }
        for (k, side) in ["L", "R"].iter().enumerate() {
            // Voies 3D mélangées puis corrigées.
            nodes.push(format!(r#"{{ type = builtin label = mixer name = hmix{side} }}"#));
            for (i, (c, _)) in SURROUND_3D.iter().enumerate() {
                links.push(format!(r#"{{ output = "sp_{c}:Out {side}" input = "hmix{side}:In {}" }}"#, i + 1));
            }
            let mut prev = format!("hmix{side}:Out");
            for (i, (label, f, q, g)) in HRTF_FIX.iter().enumerate() {
                nodes.push(format!(r#"{{ type = builtin label = {label} name = hfix{side}{i} control = {{ "Freq" = {f}.0 "Q" = {q:.2} "Gain" = {g:.1} }} }}"#));
                links.push(format!(r#"{{ output = "{prev}" input = "hfix{side}{i}:In" }}"#));
                prev = format!("hfix{side}{i}:Out");
            }
            // Oreille : voies sèches + voies 3D corrigées.
            let gains: Vec<String> = SURROUND_DRY.iter().enumerate()
                .map(|(i, (_, l, r))| format!(r#""Gain {}" = {:.3}"#, i + 1, if k == 0 { l } else { r })).collect();
            nodes.push(format!(r#"{{ type = builtin label = mixer name = mix{side} control = {{ {} "Gain 5" = 1.0 }} }}"#, gains.join(" ")));
            for (i, (c, l, r)) in SURROUND_DRY.iter().enumerate() {
                if (if k == 0 { *l } else { *r }) > 0.0 { links.push(format!(r#"{{ output = "cp_{c}:Out" input = "mix{side}:In {}" }}"#, i + 1)); }
            }
            links.push(format!(r#"{{ output = "{prev}" input = "mix{side}:In 5" }}"#));
            heads[k] = format!("mix{side}:Out");
        }
        let input = |c: &str| if SURROUND_3D.iter().any(|x| x.0 == c) { format!(r#""sp_{c}:In""#) } else { format!(r#""cp_{c}:In""#) };
        inputs = ["FL", "FR", "FC", "LFE", "RL", "RR", "SL", "SR"].iter().map(|c| input(c)).collect();
    } else {
        inputs = vec![r#""eqL0:In""#.into(), r#""eqR0:In""#.into()];
    }
    for (k, side) in ["L", "R"].iter().enumerate() {
        for (i, f) in BANDS.iter().enumerate() {
            nodes.push(format!(
                r#"{{ type = builtin label = bq_peaking name = eq{side}{i} control = {{ "Freq" = {f}.0 "Q" = 1.0 "Gain" = {:.2} }} }}"#, s.eq[i]));
            let input = format!("eq{side}{i}:In");
            if i > 0 { links.push(format!(r#"{{ output = "eq{side}{}:Out" input = "{input}" }}"#, i - 1)); }
            else if !heads[k].is_empty() { links.push(format!(r#"{{ output = "{}" input = "{input}" }}"#, heads[k])); }
        }
        nodes.push(format!(r#"{{ type = builtin label = mixer name = pre{side} control = {{ "Gain 1" = {pre:.4} }} }}"#));
        links.push(format!(r#"{{ output = "eq{side}9:Out" input = "pre{side}:In 1" }}"#));
    }
    let (channels, positions) = if s.spatial { (8, "FL FR FC LFE RL RR SL SR") } else { (2, "FL FR") };
    let desc = if s.spatial { "Casque HyperX 7.1 (Hyper Ouie)" } else { "Casque HyperX (Hyper Ouie)" };
    let mut conf = format!(r#"# Fichier écrit par Hyper Ouie : ne pas modifier à la main.
# Pas de module-rt : en temps réel, le noyau tuait le processus (limite de
# 200 ms de calcul sans pause) pendant certains jeux ; la chaîne ne prend que
# 1 à 2 % d'un cœur, la priorité normale suffit.
context.properties = {{ log.level = 1 }}
context.spa-libs = {{
    audio.convert.* = audioconvert/libspa-audioconvert
    support.*       = support/libspa-support
}}
context.modules = [
  {{ name = libpipewire-module-protocol-native }}
  {{ name = libpipewire-module-client-node }}
  {{ name = libpipewire-module-adapter }}
  {{ name = libpipewire-module-filter-chain
    args = {{
      node.description = "{desc}"
      media.name = "{desc}"
      filter.graph = {{
        nodes = [
          {nodes}
        ]
        links = [
          {links}
        ]
        inputs = [ {inputs} ]
        outputs = [ "preL:Out" "preR:Out" ]
      }}
      capture.props = {{
        node.name = "{SINK}"
        media.class = Audio/Sink
        audio.channels = {channels}
        audio.position = [ {positions} ]
        priority.session = 2000
      }}
      playback.props = {{
        node.name = "hyperouie_sortie"
        node.passive = true
        audio.channels = 2
        audio.position = [ FL FR ]
        target.object = "{sink}"
      }}
    }}
  }}
"#,
        nodes = nodes.join("\n          "), links = links.join("\n          "), inputs = inputs.join(" "));
    if let (true, Some(src)) = (s.mic_filter(), source) {
        conf.push_str(&format!(r#"  {{ name = libpipewire-module-echo-cancel
    args = {{
      library.name = aec/libspa-aec-webrtc
      monitor.mode = true
      aec.args = {{
        webrtc.noise_suppression = {ns}
        webrtc.gain_control = {agc}
        webrtc.high_pass_filter = true
      }}
      capture.props = {{
        node.name = "hyperouie_micro_brut"
        target.object = "{src}"
        node.passive = true
      }}
      source.props = {{
        node.name = "{SOURCE}"
        node.description = "Micro HyperX (Hyper Ouie)"
        priority.session = 2000
      }}
    }}
  }}
"#, ns = s.noise, agc = s.agc));
    }
    conf.push_str("]\n");
    conf
}

fn build_unit(rule: bool, sidetone_cmd: Option<String>) -> String {
    let bind = if rule { format!("BindsTo={DEVICE_UNIT}\nAfter={DEVICE_UNIT}\n") } else { String::new() };
    let post = sidetone_cmd.map(|c| format!("ExecStartPost=-{c}\n")).unwrap_or_default();
    let wanted = if rule { DEVICE_UNIT } else { "pipewire.service" };
    format!(r#"# Fichier écrit par Hyper Ouie : ne pas modifier à la main.
[Unit]
Description=Hyper Ouie : effets du casque HyperX
After=pipewire.service pipewire-pulse.service wireplumber.service
PartOf=pipewire.service
# Pas de bascule sans fin entre sorties si la chaîne plante en boucle.
StartLimitIntervalSec=60
StartLimitBurst=3
{bind}
[Service]
ExecStart=/usr/bin/pipewire -c {conf}
{post}Restart=on-failure
RestartSec=2

[Install]
WantedBy={wanted}
"#, conf = conf_path().display())
}

/// Chemin du programme à relancer depuis le service (l'AppImage si on en vient).
pub fn self_exe() -> Option<String> {
    std::env::var("APPIMAGE").ok().filter(|s| !s.is_empty())
        .or_else(|| std::env::current_exe().ok().map(|p| p.display().to_string()))
}

fn systemctl(args: &[&str]) -> Result<(), String> {
    let o = Command::new("systemctl").arg("--user").args(args).output().map_err(|e| format!("systemctl : {e}"))?;
    if o.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
}

fn wait_for(f: impl Fn(&Devices) -> bool) -> Devices {
    for _ in 0..30 {
        let d = scan();
        if f(&d) { return d; }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    scan()
}

/// Écrit le fichier PipeWire de la chaîne d'effets (pris en compte au prochain lancement).
pub fn write_conf(s: &Settings, d: &Devices) -> Result<(), String> {
    let Some(sink) = d.sink.clone() else {
        return Err("Branche le casque pour activer les effets.".into());
    };
    let sofa = sofa_path();
    if s.spatial && !sofa.exists() {
        let _ = std::fs::create_dir_all(sofa.parent().unwrap());
        std::fs::write(&sofa, include_bytes!("../resources/kemar.sofa")).map_err(|e| format!("Fichier du son 3D : {e}"))?;
    }
    std::fs::create_dir_all(config_dir()).map_err(|e| e.to_string())?;
    std::fs::write(conf_path(), build_conf(s, &sink, d.source.as_deref(), &sofa.display().to_string())).map_err(|e| e.to_string())
}

/// Vrai si le fichier PipeWire en place ne correspond plus aux réglages
/// (par exemple après une mise à jour de l'app qui change la chaîne d'effets).
pub fn conf_outdated(s: &Settings, d: &Devices) -> bool {
    let Some(sink) = &d.sink else { return false };
    let want = build_conf(s, sink, d.source.as_deref(), &sofa_path().display().to_string());
    std::fs::read_to_string(conf_path()).map(|c| c != want).unwrap_or(true)
}

/// Écrit le service systemd et l'active (sans le relancer).
pub fn write_unit(s: &Settings, d: &Devices) -> Result<(), String> {
    let _ = std::fs::create_dir_all(unit_path().parent().unwrap());
    let st = if s.sidetone && d.rule_installed { self_exe().map(|e| format!("\"{e}\" --retour-micro")) } else { None };
    // L'ancienne cible d'installation doit être retirée avant d'écrire la nouvelle.
    let _ = systemctl(&["disable", SERVICE]);
    std::fs::write(unit_path(), build_unit(d.rule_installed, st)).map_err(|e| e.to_string())?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", SERVICE])
}

/// Écrit la configuration et (re)lance ou arrête la chaîne d'effets.
pub fn apply(s: &Settings) -> Result<String, String> {
    let d = scan();
    set_upmix_dropins(s.enabled && s.spatial);
    if !s.enabled {
        let _ = systemctl(&["disable", "--now", SERVICE]);
        let d = wait_for(|d| !d.ouie_sink);
        if let Some(k) = &d.sink { let _ = run("pactl", &["set-default-sink", k]); }
        if let Some(m) = &d.source { let _ = run("pactl", &["set-default-source", m]); }
        return Ok("Effets coupés : le casque fonctionne sans Hyper Ouie.".into());
    }
    write_conf(s, &d)?;
    write_unit(s, &d)?;
    let _ = systemctl(&["reset-failed", SERVICE]);
    systemctl(&["restart", SERVICE]).map_err(|e| format!("Le service n'a pas démarré : {e}"))?;
    let d = wait_for(|d| d.ouie_sink && (!s.mic_filter() || d.source.is_none() || d.ouie_source));
    if !d.ouie_sink { return Err("La sortie Hyper Ouie n'est pas apparue. Débranche et rebranche le casque, puis réessaie.".into()); }
    let _ = run("pactl", &["set-default-sink", SINK]);
    if s.mic_filter() && d.ouie_source { let _ = run("pactl", &["set-default-source", SOURCE]); }
    else if let Some(m) = &d.source { let _ = run("pactl", &["set-default-source", m]); }
    Ok("Effets actifs : le son passe par Hyper Ouie.".into())
}

/// Fichiers PipeWire qui empêchent de « gonfler » le stéréo en 7.1 (voies
/// centre/caisson/arrière inventées) : sinon YouTube ou la musique passent par
/// six haut-parleurs virtuels et le son devient creux. Pris en compte par les
/// nouvelles connexions au son après la prochaine ouverture de session.
fn upmix_dropins() -> [PathBuf; 2] {
    let base = home().join(".config/pipewire");
    [base.join("client.conf.d/hyperouie-sans-upmix.conf"), base.join("pipewire-pulse.conf.d/hyperouie-sans-upmix.conf")]
}

pub fn set_upmix_dropins(spatial: bool) {
    for p in upmix_dropins() {
        if spatial {
            let _ = std::fs::create_dir_all(p.parent().unwrap());
            let _ = std::fs::write(&p, "# Écrit par Hyper Ouie (son 3D) : le stéréo reste stéréo au lieu d'être étalé en 7.1.\nstream.properties = {\n    channelmix.upmix = false\n}\n");
        } else {
            let _ = std::fs::remove_file(&p);
        }
    }
}

/// Coupe en direct l'étalement stéréo → 7.1 des flux déjà ouverts.
/// Renvoie les identifiants traités (pour ne pas les refaire).
pub fn fix_streams(done: &mut std::collections::HashSet<u64>) {
    let Some(o) = Command::new("pw-dump").arg("Node").output().ok() else { return };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&o.stdout) else { return };
    let ids: Vec<u64> = v.as_array().into_iter().flatten()
        .filter(|n| n["info"]["props"]["media.class"].as_str() == Some("Stream/Output/Audio"))
        .filter(|n| !n["info"]["props"]["node.name"].as_str().unwrap_or("").starts_with("hyperouie"))
        .filter_map(|n| n["id"].as_u64()).collect();
    done.retain(|i| ids.contains(i));
    for id in ids {
        if done.insert(id) {
            let _ = Command::new("pw-cli").args(["s", &id.to_string(), "Props", r#"{ params = [ "channelmix.upmix" false ] }"#]).output();
        }
    }
}

/// Règle l'égaliseur en direct, sans relancer la chaîne (et sans coupure).
pub fn live_eq(eq: &[f32; 10]) -> Result<(), String> {
    let id = node_id(SINK).ok_or("sortie Hyper Ouie introuvable")?;
    let pre = preamp(eq);
    let mut p = Vec::new();
    for side in ["L", "R"] {
        for (i, g) in eq.iter().enumerate() { p.push(format!(r#""eq{side}{i}:Gain" {g:.2}"#)); }
        p.push(format!(r#""pre{side}:Gain 1" {pre:.4}"#));
    }
    let o = Command::new("pw-cli").args(["s", &id.to_string(), "Props", &format!("{{ params = [ {} ] }}", p.join(" "))])
        .output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).into()) }
}

fn node_id(name: &str) -> Option<u64> {
    let o = Command::new("pw-dump").arg("Node").output().ok()?;
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).ok()?;
    v.as_array()?.iter().find(|n| n["info"]["props"]["node.name"].as_str() == Some(name)).and_then(|n| n["id"].as_u64())
}

/// Installe la règle udev (mot de passe demandé par pkexec).
pub fn install_rule() -> Result<(), String> {
    let products = PRODUCTS.join("|");
    let rule = format!(
        "# Hyper Ouie : accès au casque HyperX Cloud III (retour micro) et effets qui suivent son branchement.\n\
SUBSYSTEM==\"hidraw\", ATTRS{{idVendor}}==\"03f0\", ATTRS{{idProduct}}==\"{products}\", TAG+=\"uaccess\"\n\
SUBSYSTEM==\"sound\", KERNEL==\"card*\", ATTRS{{idVendor}}==\"03f0\", ATTRS{{idProduct}}==\"{products}\", TAG+=\"systemd\", ENV{{SYSTEMD_ALIAS}}+=\"/sys/hyperouie/casque\"\n");
    let script = r#"set -e
printf '%s' "$1" > "$2"
chmod 644 "$2"
udevadm control --reload-rules
udevadm trigger --action=change --subsystem-match=hidraw --subsystem-match=sound
udevadm settle || true"#;
    let o = Command::new("pkexec").args(["/bin/sh", "-c", script, "sh", &rule, UDEV_RULE]).output()
        .map_err(|e| format!("Impossible de lancer pkexec ({e})."))?;
    match o.status.code() {
        Some(0) => Ok(()),
        Some(126) | Some(127) => Err("Autorisation annulée.".into()),
        _ => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
    }
}

/// Enregistre quelques secondes au micro puis les rejoue dans le casque.
pub fn mic_test(source: &str, secs: u64) -> Result<(), String> {
    let path = std::env::temp_dir().join("hyperouie-test-micro.wav");
    let mut child = Command::new("pw-record").args(["--target", source, "--channels", "1", "--rate", "48000"]).arg(&path)
        .spawn().map_err(|e| format!("pw-record : {e}"))?;
    std::thread::sleep(std::time::Duration::from_secs(secs));
    unsafe { libc::kill(child.id() as i32, libc::SIGINT); }
    let _ = child.wait();
    let o = Command::new("pw-play").arg(&path).output().map_err(|e| format!("pw-play : {e}"))?;
    let _ = std::fs::remove_file(&path);
    if o.status.success() { Ok(()) } else { Err("La lecture de l'essai a échoué.".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conf_stereo_and_surround() {
        let mut s = Settings { enabled: true, ..Default::default() };
        s.eq[2] = 6.0;
        let c = build_conf(&s, "casque", Some("micro"), "/x.sofa");
        assert!(c.contains(r#"inputs = [ "eqL0:In" "eqR0:In" ]"#));
        assert!(c.contains(r#"{ output = "eqL1:Out" input = "eqL2:In" }"#));
        assert!(c.contains("\"Gain\" = 6.00"));
        assert!(c.contains("\"Gain 1\" = 0.5012"));
        assert!(c.contains("webrtc.noise_suppression = true"));
        assert!(!c.contains("sofa"));
        s.spatial = true; s.noise = false;
        let c = build_conf(&s, "casque", Some("micro"), "/x.sofa");
        assert!(c.contains(r#"{ output = "mixL:Out" input = "eqL0:In" }"#));
        assert!(c.contains(r#"{ output = "sp_SR:Out R" input = "hmixR:In 4" }"#));
        assert!(c.contains(r#"{ output = "cp_FC:Out" input = "mixL:In 3" }"#));
        assert!(!c.contains(r#"{ output = "cp_FR:Out" input = "mixL:In 2" }"#));
        assert!(c.contains(r#"inputs = [ "cp_FL:In" "cp_FR:In" "cp_FC:In" "cp_LFE:In" "sp_RL:In" "sp_RR:In" "sp_SL:In" "sp_SR:In" ]"#));
        assert!(c.contains("audio.channels = 8"));
        assert!(!c.contains("echo-cancel"));
        assert_eq!(c.matches('{').count(), c.matches('}').count());
        // OUIE_DUMP=dossier : écrit les deux variantes pour les essayer avec `pipewire -c`.
        if let Ok(dir) = std::env::var("OUIE_DUMP") {
            let d = scan();
            let (k, m) = (d.sink.unwrap_or_default(), d.source.unwrap_or_default());
            let sofa = format!("{}/resources/kemar.sofa", env!("CARGO_MANIFEST_DIR"));
            let mut s = Settings { enabled: true, eq: PRESETS[1].2, ..Default::default() };
            std::fs::write(format!("{dir}/stereo.conf"), build_conf(&s, &k, Some(&m), &sofa)).unwrap();
            s.spatial = true; s.agc = true;
            std::fs::write(format!("{dir}/surround.conf"), build_conf(&s, &k, Some(&m), &sofa)).unwrap();
        }
    }

    #[test]
    fn preamp_only_cuts() {
        assert_eq!(preamp(&[0.0; 10]), 1.0);
        assert_eq!(preamp(&[-6.0; 10]), 1.0);
        assert!((preamp(&PRESETS[2].2) - 0.501).abs() < 0.01);
    }
}

/// Essai réel (modifie la sortie son pendant quelques secondes) :
/// `cargo test --release -- --ignored --nocapture vrai_cycle`
#[cfg(test)]
mod real {
    use super::*;
    fn alive() -> bool {
        Command::new("timeout").args(["3", "pw-cli", "info", "0"]).output().is_ok_and(|o| o.status.success())
    }
    #[test]
    #[ignore]
    fn vrai_cycle() {
        let mut s = Settings { enabled: true, preset: "Jeux".into(), eq: PRESETS[1].2, ..Default::default() };
        println!("activer : {:?}", apply(&s));
        let d = scan();
        println!("sortie par défaut {} / ouie_casque {} / ouie_micro {} / pipewire {}", d.default_sink, d.ouie_sink, d.ouie_source, alive());
        assert!(d.ouie_sink && d.default_sink == SINK);
        s.eq = PRESETS[2].2;
        println!("égaliseur en direct : {:?}", live_eq(&s.eq));
        s.spatial = true; s.agc = true;
        println!("son 3D : {:?}", apply(&s));
        println!("pipewire {}", alive());
        assert!(alive());
        s.enabled = false;
        println!("couper : {:?}", apply(&s));
        let d = scan();
        println!("sortie par défaut {} / ouie_casque {} / pipewire {}", d.default_sink, d.ouie_sink, alive());
        assert!(!d.ouie_sink && alive());
    }
}
