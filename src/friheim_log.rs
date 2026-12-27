//! Friheim client log + debug flags.
//!
//! The client always writes a timestamped log file (on by default), so a
//! player never needs `tee` to capture missing-image warnings or debug
//! output. Behaviour is set in `friheim-client.toml` (a small TOML subset:
//! `[log]` / `[debug]` sections, `key = value`, `#` comments) and the
//! historical `RUSTNAROK_CLIENT_*` environment variables still override it.
//!
//! Config file lookup, first hit wins:
//! 1. `$FRIHEIM_CLIENT_CONFIG` / `$RUSTNAROK_CLIENT_CONFIG`
//! 2. `./friheim-client.toml` in the working directory
//! 3. built-in defaults (log on, `logs/client.log`, 5 MiB rotation)

use std::fmt;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// How closely the player's drawn motion follows the server's word.
/// `Lockstep` is the strict end: no local prediction, no smoothing glide,
/// corrections land exactly where the server put the player. The looser
/// levels trade exactness for a smoother picture (a longer shown delay
/// and gliding corrections), like the classic client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reconciliation {
    Loose,
    Balanced,
    Tight,
    Lockstep,
}

impl Reconciliation {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "loose" | "0" => Some(Self::Loose),
            "balanced" | "1" => Some(Self::Balanced),
            "tight" | "2" => Some(Self::Tight),
            "lockstep" | "3" => Some(Self::Lockstep),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Loose => "loose",
            Self::Balanced => "balanced",
            Self::Tight => "tight",
            Self::Lockstep => "lockstep",
        }
    }

    /// How far behind the server tick the player's walk is drawn.
    pub fn player_delay_ms(self) -> i64 {
        match self {
            Self::Loose => 180,
            Self::Balanced => 72,
            Self::Tight => 24,
            Self::Lockstep => 0,
        }
    }

    /// How far a stop correction may glide instead of landing at once.
    pub fn glide_cells(self) -> f32 {
        match self {
            Self::Loose | Self::Balanced => 3.0,
            Self::Tight => 1.0,
            Self::Lockstep => 0.0,
        }
    }

    pub fn exact(self) -> bool {
        self == Self::Lockstep
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    /// Write the log file at all. Default: true.
    pub log_enabled: bool,
    /// Log file path, relative to the working directory. Default: `logs/client.log`.
    pub log_path: PathBuf,
    /// Rotate to `<path>.old` past this size. Default: 5 MiB.
    pub log_max_bytes: u64,
    /// `[debug-walk]` click-to-move diagnostics. Default: false.
    pub debug_walk: bool,
    /// Keep the system cursor visible instead of the client's sprite cursor.
    /// Default: false (the Friheim config turns it on for Wayland).
    pub system_cursor: bool,
    /// `[game] reconciliation`: loose..lockstep. Default: lockstep.
    pub reconciliation: Reconciliation,
    /// Packet trace mode, as `RUSTNAROK_CLIENT_TRACE` (`1`, `full`, ...).
    pub trace: Option<String>,
    /// Where the effective config came from, for the startup line.
    pub source: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            log_enabled: true,
            log_path: PathBuf::from("logs/client.log"),
            log_max_bytes: 5 * 1024 * 1024,
            debug_walk: false,
            system_cursor: false,
            reconciliation: Reconciliation::Lockstep,
            trace: None,
            source: "built-in defaults".into(),
        }
    }
}

struct State {
    config: Config,
    file: Option<std::fs::File>,
    written: u64,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();

fn env_flag(name: &str) -> Option<bool> {
    std::env::var_os(name).map(|value| value != "0" && !value.is_empty())
}

/// Parse the small TOML subset we document. Unknown keys are returned as
/// warnings instead of failing startup: a typo must never stop the game.
fn parse(text: &str, config: &mut Config) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut section = String::new();
    for (number, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            section = name.trim().to_owned();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            warnings.push(format!("config line {}: not key = value: {raw:?}", number + 1));
            continue;
        };
        let key = key.trim();
        let value = value.trim().trim_matches('"').trim_matches('\'');
        let boolean = |warnings: &mut Vec<String>| match value {
            "true" | "1" | "yes" | "on" => Some(true),
            "false" | "0" | "no" | "off" => Some(false),
            _ => {
                warnings.push(format!("config line {}: {key} wants true/false, got {value:?}", number + 1));
                None
            }
        };
        match (section.as_str(), key) {
            ("log", "enabled") => {
                if let Some(on) = boolean(&mut warnings) {
                    config.log_enabled = on;
                }
            }
            ("log", "path") => config.log_path = PathBuf::from(value),
            ("log", "max_mb") => match value.parse::<u64>() {
                Ok(mb) if mb > 0 => config.log_max_bytes = mb * 1024 * 1024,
                _ => warnings.push(format!("config line {}: max_mb wants a positive number, got {value:?}", number + 1)),
            },
            ("debug", "walk") => {
                if let Some(on) = boolean(&mut warnings) {
                    config.debug_walk = on;
                }
            }
            ("debug", "system_cursor") => {
                if let Some(on) = boolean(&mut warnings) {
                    config.system_cursor = on;
                }
            }
            ("game", "reconciliation") => match Reconciliation::parse(value) {
                Some(level) => config.reconciliation = level,
                None => warnings.push(format!("config line {}: reconciliation wants loose|balanced|tight|lockstep, got {value:?}", number + 1)),
            },
            ("debug", "trace") => {
                config.trace = match value {
                    "" | "false" | "0" | "off" => None,
                    other => Some(other.to_owned()),
                }
            }
            _ => warnings.push(format!("config line {}: unknown key [{section}] {key}", number + 1)),
        }
    }
    warnings
}

fn load_config() -> (Config, Vec<String>) {
    let mut config = Config::default();
    let mut warnings = Vec::new();
    let named =
        std::env::var_os("FRIHEIM_CLIENT_CONFIG").or_else(|| std::env::var_os("RUSTNAROK_CLIENT_CONFIG")).filter(|path| !path.is_empty()).map(PathBuf::from);
    let path = named.or_else(|| {
        let local = PathBuf::from("friheim-client.toml");
        local.exists().then_some(local)
    });
    if let Some(path) = path {
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                warnings = parse(&text, &mut config);
                config.source = path.display().to_string();
            }
            Err(error) => warnings.push(format!("config {}: {error} (using defaults)", path.display())),
        }
    }
    // Environment overrides, keeping the historical switches working.
    if let Some(on) = env_flag("RUSTNAROK_CLIENT_LOG") {
        config.log_enabled = on;
    }
    if let Some(path) = std::env::var_os("RUSTNAROK_CLIENT_LOG_PATH").filter(|path| !path.is_empty()) {
        config.log_path = PathBuf::from(path);
    }
    if let Some(on) = env_flag("RUSTNAROK_CLIENT_DEBUG_WALK") {
        config.debug_walk = on;
    }
    if let Some(on) = env_flag("RUSTNAROK_CLIENT_SYSTEM_CURSOR") {
        config.system_cursor = on;
    }
    if let Ok(level) = std::env::var("RUSTNAROK_CLIENT_RECONCILIATION") {
        match Reconciliation::parse(&level) {
            Some(level) => config.reconciliation = level,
            None => warnings.push(format!("RUSTNAROK_CLIENT_RECONCILIATION wants loose|balanced|tight|lockstep, got {level:?}")),
        }
    }
    if let Ok(trace) = std::env::var("RUSTNAROK_CLIENT_TRACE") {
        config.trace = Some(trace);
    }
    (config, warnings)
}

fn open_log(config: &Config) -> (Option<std::fs::File>, u64) {
    if !config.log_enabled {
        return (None, 0);
    }
    if let Some(parent) = config.log_path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(parent);
    }
    // Rotate a previous run's oversized log before appending.
    if let Ok(meta) = std::fs::metadata(&config.log_path)
        && meta.len() > config.log_max_bytes
    {
        let _ = std::fs::rename(&config.log_path, config.log_path.with_extension("log.old"));
    }
    match std::fs::OpenOptions::new().create(true).append(true).open(&config.log_path) {
        Ok(file) => {
            let written = file.metadata().map_or(0, |meta| meta.len());
            (Some(file), written)
        }
        Err(error) => {
            eprintln!("friheim log {}: {error} (continuing without a log file)", config.log_path.display());
            (None, 0)
        }
    }
}

/// Load config and open the log. Call once, first thing in `main`.
/// Safe to call again: later calls do nothing.
pub fn init() {
    STATE.get_or_init(|| {
        let (config, warnings) = load_config();
        let (file, written) = open_log(&config);
        let state = Mutex::new(State { config, file, written });
        // Startup banner: version + effective config, never secrets.
        let banner = {
            let guard = state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let c = &guard.config;
            format!(
                "friheim-client {} starting; config={} log={} log_path={} log_max_mb={} debug_walk={} system_cursor={} reconciliation={} trace={}",
                env!("CARGO_PKG_VERSION"),
                c.source,
                c.log_enabled,
                c.log_path.display(),
                c.log_max_bytes / (1024 * 1024),
                c.debug_walk,
                c.system_cursor,
                c.reconciliation.name(),
                c.trace.as_deref().unwrap_or("off"),
            )
        };
        write_to(&state, &banner);
        for warning in warnings {
            write_to(&state, &warning);
        }
        state
    });
}

/// The effective config. Before `init()` this is the built-in defaults,
/// so library code and tests never create a log file by accident.
pub fn config() -> Config {
    match STATE.get() {
        Some(state) => state.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).config.clone(),
        None => Config::default(),
    }
}

pub fn debug_walk() -> bool {
    STATE.get().is_some_and(|state| state.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).config.debug_walk)
        || env_flag("RUSTNAROK_CLIENT_DEBUG_WALK").unwrap_or(false)
}

pub fn reconciliation() -> Reconciliation {
    std::env::var("RUSTNAROK_CLIENT_RECONCILIATION").ok().and_then(|level| Reconciliation::parse(&level)).unwrap_or_else(|| config().reconciliation)
}

pub fn system_cursor() -> bool {
    STATE.get().is_some_and(|state| state.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).config.system_cursor)
        || env_flag("RUSTNAROK_CLIENT_SYSTEM_CURSOR").unwrap_or(false)
}

/// UTC timestamp `YYYY-MM-DDTHH:MM:SSZ` without a date dependency.
fn timestamp() -> String {
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, day_seconds) = ((seconds / 86_400) as i64, seconds % 86_400);
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", day_seconds / 3_600, (day_seconds % 3_600) / 60, day_seconds % 60)
}

fn write_to(state: &Mutex<State>, message: &str) {
    let line = format!("[{}] {message}\n", timestamp());
    eprint!("{line}");
    let mut guard = state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if guard.file.is_some() && guard.written > guard.config.log_max_bytes {
        guard.file = None;
        let _ = std::fs::rename(&guard.config.log_path, guard.config.log_path.with_extension("log.old"));
        let (file, written) = open_log(&guard.config);
        guard.file = file;
        guard.written = written;
    }
    if let Some(file) = guard.file.as_mut() {
        let _ = file.write_all(line.as_bytes());
        let _ = file.flush();
        guard.written += line.len() as u64;
    }
}

/// One log line: stderr (as before) plus the log file, timestamped.
/// Before `init()` it is stderr only, so tests stay clean.
pub fn write(args: fmt::Arguments<'_>) {
    let message = args.to_string();
    match STATE.get() {
        Some(state) => write_to(state, &message),
        None => eprintln!("{message}"),
    }
}

/// `eprintln!` replacement that also lands in the log file.
#[macro_export]
macro_rules! client_log {
    ($($arg:tt)*) => {
        $crate::friheim_log::write(format_args!($($arg)*))
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_documented_config() {
        let mut config = Config::default();
        let warnings = parse(
            "[log]\nenabled = true\npath = \"logs/client.log\"\nmax_mb = 2\n\n[game]\nreconciliation = \"tight\"\n\n[debug]\nwalk = true\nsystem_cursor = true\ntrace = \"full\"\n",
            &mut config,
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(config.log_enabled && config.debug_walk && config.system_cursor);
        assert_eq!(config.reconciliation, Reconciliation::Tight);
        assert_eq!(config.log_path, PathBuf::from("logs/client.log"));
        assert_eq!(config.log_max_bytes, 2 * 1024 * 1024);
        assert_eq!(config.trace.as_deref(), Some("full"));
    }

    #[test]
    fn unknown_keys_warn_instead_of_failing() {
        let mut config = Config::default();
        let warnings = parse("[log]\nenabled = maybe\nbogus = 1\nnonsense\n", &mut config);
        assert_eq!(warnings.len(), 3, "{warnings:?}");
        assert!(config.log_enabled, "bad value keeps the default");
    }

    #[test]
    fn reconciliation_levels_run_loose_to_lockstep() {
        assert_eq!(Config::default().reconciliation, Reconciliation::Lockstep);
        let levels = [Reconciliation::Loose, Reconciliation::Balanced, Reconciliation::Tight, Reconciliation::Lockstep];
        assert!(levels.windows(2).all(|pair| pair[0].player_delay_ms() > pair[1].player_delay_ms()));
        assert_eq!(Reconciliation::Lockstep.player_delay_ms(), 0);
        assert_eq!(Reconciliation::Lockstep.glide_cells(), 0.0);
        assert!(Reconciliation::Lockstep.exact() && !Reconciliation::Tight.exact());
        for level in levels {
            assert_eq!(Reconciliation::parse(level.name()), Some(level));
        }
        assert_eq!(Reconciliation::parse("bogus"), None);
    }

    #[test]
    fn timestamp_is_iso_utc() {
        let stamp = timestamp();
        assert_eq!(stamp.len(), 20, "{stamp}");
        assert!(stamp.ends_with('Z') && stamp.as_bytes()[10] == b'T', "{stamp}");
    }
}
