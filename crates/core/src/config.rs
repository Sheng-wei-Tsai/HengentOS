use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub profile: Profile,
    #[serde(default)]
    pub tools: ToolPaths,
    #[serde(default)]
    pub paths: PathsConfig,
    pub ai: AiConfig,
    pub guard: GuardConfig,
    pub media: MediaConfig,
    pub projects_focus: ProjectsFocusConfig,
    #[serde(default)]
    pub quality: QualityConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualityConfig {
    pub min_signal_score: u8,
    pub block_hype_clickbait: bool,
}

impl Default for QualityConfig {
    fn default() -> Self {
        Self {
            min_signal_score: 65,
            block_hype_clickbait: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PathsConfig {
    pub brain_dir: PathBuf,
    pub courses_dir: PathBuf,
    pub projects_dir: PathBuf,
    pub data_dir: PathBuf,
    pub job_search_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub display_name: String,
    pub language: String,
    pub github_user: Option<String>,
    pub time_zone: Option<String>,
    pub australian_scoring: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolPaths {
    pub resume: Option<PathBuf>,
    pub career_index: Option<PathBuf>,
    pub job_funnel: Option<PathBuf>,
    pub market_dir: Option<PathBuf>,
    pub tailor: Option<PathBuf>,
    pub applications_dir: Option<PathBuf>,
    pub agentos_pm_dir: Option<PathBuf>,
    pub python: Option<PathBuf>,
}

impl Default for PathsConfig {
    fn default() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        Self::for_home(&home)
    }
}

impl PathsConfig {
    fn for_home(home: &Path) -> Self {
        Self {
            brain_dir: home.join("Documents/Notes"),
            projects_dir: home.join("Projects"),
            courses_dir: home.join("Courses"),
            data_dir: crate::AppPaths::new(home).legacy_dir(),
            job_search_dir: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiConfig {
    pub gemini_model: String,
    pub ollama_url: String,
    pub ollama_model: String,
    pub ollama_embed_model: String,
    pub ollama_keep_alive: String,
    pub daily_external_limit: usize,
    pub daily_local_course_limit: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardConfig {
    pub max_ram_percent: f64,
    pub max_cpu_percent: f64,
    pub max_swap_used_gb: f64,
    pub min_battery_percent: f64,
    pub require_normal_memory_pressure: bool,
    pub fallback_to_cloud_when_busy: bool,
}

impl Default for GuardConfig {
    fn default() -> Self {
        Self {
            max_ram_percent: 75.0,
            max_cpu_percent: 70.0,
            max_swap_used_gb: 4.0,
            min_battery_percent: 30.0,
            require_normal_memory_pressure: true,
            fallback_to_cloud_when_busy: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaConfig {
    pub enable_clip_download: bool,
    pub clip_duration_secs: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectsFocusConfig {
    pub active: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourcesFile {
    pub sources: Vec<SourceConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceConfig {
    pub id: String,
    pub name: String,
    pub kind: SourceKind,
    pub target: String,
    pub skill_domain: SkillDomain,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    YoutubeChannel,
    GithubRepo,
    LocalCourses,
    BrainRaw,
}

impl fmt::Display for SourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SourceKind::YoutubeChannel => write!(f, "youtube_channel"),
            SourceKind::GithubRepo => write!(f, "github_repo"),
            SourceKind::LocalCourses => write!(f, "local_courses"),
            SourceKind::BrainRaw => write!(f, "brain_raw"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillDomain {
    AiWorkflow,
    SystemDesign,
    DsaAlgorithms,
    ReverseEng,
    RustSystems,
    FrontendCraft,
}

impl fmt::Display for SkillDomain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SkillDomain::AiWorkflow => write!(f, "ai_workflow"),
            SkillDomain::SystemDesign => write!(f, "system_design"),
            SkillDomain::DsaAlgorithms => write!(f, "dsa_algorithms"),
            SkillDomain::ReverseEng => write!(f, "reverse_eng"),
            SkillDomain::RustSystems => write!(f, "rust_systems"),
            SkillDomain::FrontendCraft => write!(f, "frontend_craft"),
        }
    }
}

impl AppConfig {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read config at {}", path.display()))?;
        let cfg: Self =
            toml::from_str(&raw).with_context(|| format!("invalid TOML in {}", path.display()))?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<()> {
        let p = &self.paths;
        for path in [&p.brain_dir, &p.projects_dir, &p.courses_dir, &p.data_dir]
            .into_iter()
            .chain(p.job_search_dir.iter())
        {
            anyhow::ensure!(path.is_absolute(), "expected an absolute folder path");
        }
        self.zone()?;
        Ok(())
    }

    pub fn zone(&self) -> Result<chrono_tz::Tz> {
        match self.profile.time_zone.as_deref() {
            Some(name) => name
                .parse()
                .map_err(|_| anyhow::anyhow!("invalid IANA time zone")),
            None => Ok(system_zone()),
        }
    }

    pub fn db_path(&self) -> PathBuf {
        self.paths.data_dir.join("learnforge.db")
    }
}

impl SourcesFile {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.try_exists()? {
            return Ok(Self { sources: vec![] });
        }
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read sources at {}", path.display()))?;
        toml::from_str(&raw).with_context(|| format!("invalid TOML in {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let serialized = toml::to_string_pretty(self)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serialized)
            .with_context(|| format!("failed to write sources at {}", path.display()))?;
        Ok(())
    }
}

pub use chrono_tz::Tz as TimeZone;

fn system_zone() -> chrono_tz::Tz {
    iana_time_zone::get_timezone()
        .ok()
        .and_then(|z| z.parse().ok())
        .unwrap_or(chrono_tz::UTC)
}

// One profile per process. Resolve before starting background services.
static ZONE: std::sync::OnceLock<chrono_tz::Tz> = std::sync::OnceLock::new();
pub fn initialize_zone(cfg: &AppConfig) -> Result<()> {
    let _ = ZONE.set(cfg.zone()?);
    Ok(())
}

pub fn local_zone() -> chrono_tz::Tz {
    ZONE.get().copied().unwrap_or_else(system_zone)
}

pub struct ConfigDir {
    pub dir: PathBuf,
    home: PathBuf,
}

impl ConfigDir {
    pub fn current() -> Result<Self> {
        let home = PathBuf::from(std::env::var_os("HOME").context("HOME unavailable")?);
        anyhow::ensure!(home.is_absolute(), "expected absolute HOME");
        Ok(Self::new(home))
    }
    pub fn new(home: PathBuf) -> Self {
        Self {
            dir: crate::AppPaths::new(&home).state_dir().join("config"),
            home,
        }
    }
    pub fn main_file(&self) -> PathBuf {
        self.dir.join("learnforge.toml")
    }

    pub fn load(&self, explicit: Option<&Path>) -> Result<AppConfig> {
        if let Some(path) = explicit {
            return AppConfig::load(path);
        }
        if self.main_file().try_exists()? {
            return AppConfig::load(&self.main_file());
        }
        let mut cfg: AppConfig =
            toml::from_str(include_str!("../../../config/learnforge.example.toml"))?;
        cfg.paths = PathsConfig::for_home(&self.home);
        Ok(cfg)
    }

    pub fn create(&self, cfg: &AppConfig) -> Result<()> {
        cfg.validate()?;
        self.write_new("learnforge.toml", toml::to_string_pretty(cfg)?.as_bytes())
    }

    fn write_new(&self, name: &str, bytes: &[u8]) -> Result<()> {
        use std::io::Write;
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)?;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(self.dir.join(name))?;
        file.write_all(bytes)?;
        Ok(())
    }

    pub fn migrate(&self, from: &Path, apply: bool) -> Result<Vec<String>> {
        anyhow::ensure!(
            from.join("learnforge.toml").is_file(),
            "expected a config directory containing learnforge.toml"
        );
        let mut report = Vec::new();
        for name in [
            "learnforge.toml",
            "sources.toml",
            "portfolio.toml",
            "courses.toml",
        ] {
            let src = from.join(name);
            let action = if !src.try_exists()? {
                "absent"
            } else if self.dir.join(name).try_exists()? {
                "keep"
            } else if apply {
                self.write_new(name, &std::fs::read(src)?)?;
                "copied"
            } else {
                "would copy"
            };
            report.push(format!("{action} {name}"));
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn isolated_homes_and_copy_only_migration() {
        let root = std::env::temp_dir().join(format!("config-test-{}", std::process::id()));
        let a = ConfigDir::new(root.join("a"));
        let b = ConfigDir::new(root.join("b"));
        let mut first = a.load(None).unwrap();
        let other = b.load(None).unwrap();
        assert_ne!(first.db_path(), other.db_path());
        assert!(!root.exists());
        first.paths.job_search_dir = Some(root.join("vault"));
        first.profile.display_name = "Sample".into();
        a.create(&first).unwrap();
        let original = std::fs::read(a.main_file()).unwrap();
        std::fs::write(a.dir.join("courses.toml"), "courses = []").unwrap();
        b.migrate(&a.dir, false).unwrap();
        assert!(!b.home.exists());
        std::fs::create_dir_all(&b.dir).unwrap();
        std::fs::write(b.dir.join("courses.toml"), "# existing").unwrap();
        b.migrate(&a.dir, true).unwrap();
        assert!(
            b.migrate(&a.dir, true)
                .unwrap()
                .iter()
                .all(|s| !s.starts_with("copied"))
        );
        assert_eq!(std::fs::read(a.main_file()).unwrap(), original);
        assert_eq!(std::fs::read(b.main_file()).unwrap(), original);
        assert_eq!(
            std::fs::read_to_string(b.dir.join("courses.toml")).unwrap(),
            "# existing"
        );
        assert_eq!(
            b.load(None).unwrap().paths.job_search_dir,
            first.paths.job_search_dir
        );
        assert!(b.create(&other).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn named_zone_observes_dst() {
        use chrono::{TimeZone, Utc};
        let mut cfg = ConfigDir::new("/tmp/sample".into()).load(None).unwrap();
        cfg.profile.time_zone = Some("America/New_York".into());
        let zone = cfg.zone().unwrap();
        let hour = |month| {
            Utc.with_ymd_and_hms(2026, month, 1, 12, 0, 0)
                .unwrap()
                .with_timezone(&zone)
                .format("%H")
                .to_string()
        };
        assert_eq!((hour(1), hour(7)), ("07".into(), "08".into()));
    }
}
