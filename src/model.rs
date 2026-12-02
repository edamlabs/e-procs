use serde::Deserialize;
use std::net::SocketAddr;
use std::path::PathBuf;

// ##### KIND #####

/// What a process is, read from who launched it and where it lives.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Kind {
    Agent,
    Ide,
    Terminal,
    Service,
    Desktop,
    Container,
    System,
    Kernel,
}

impl Kind {
    pub const ALL: [Self; 8] = [
        Self::Agent,
        Self::Ide,
        Self::Terminal,
        Self::Service,
        Self::Desktop,
        Self::Container,
        Self::System,
        Self::Kernel,
    ];

    /// The kinds a fresh session shows: what the user launched.
    pub const MINE: [Self; 3] = [Self::Agent, Self::Ide, Self::Terminal];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Ide => "ide",
            Self::Terminal => "terminal",
            Self::Service => "service",
            Self::Desktop => "desktop",
            Self::Container => "container",
            Self::System => "system",
            Self::Kernel => "kernel",
        }
    }
}

// ##### NETWORK #####

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Proto {
    Tcp,
    Udp,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Port {
    pub proto: Proto,
    pub addr: SocketAddr,
}

// ##### PROCESS #####

/// One process at one instant.
#[derive(Clone, Debug)]
pub struct Proc {
    pub pid: i32,
    pub name: String,
    pub cmd: String,
    pub kind: Kind,
    pub chain: Vec<(i32, String)>,
    pub cgroup: String,
    pub ports: Vec<Port>,
    pub cpu: f32,
    pub rss: u64,
    pub threads: i64,
    pub uptime: u64,
    pub vram: Option<u64>,
}

/// What only the selected process is asked for: too costly for every row.
#[derive(Clone, Debug, Default)]
pub struct Detail {
    pub pid: i32,
    pub exe: Option<PathBuf>,
    pub cwd: Option<PathBuf>,
    pub pss: Option<u64>,
    pub swap: Option<u64>,
    pub fds: Option<usize>,
    pub read: Option<u64>,
    pub write: Option<u64>,
}

// ##### CONTAINER #####

#[derive(Clone, Debug)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub project: Option<String>,
    pub service: Option<String>,
    pub state: String,
    pub status: String,
    pub ports: String,
}

// ##### ARBITER #####

/// How a tenant uses its card, as e-arbiter names it; a word this build does not know is `Unknown`, never a failure.
#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum TenantKind {
    Elastic,
    Resident,
    Burst,
    Exclusive,
    #[default]
    #[serde(other)]
    Unknown,
}

impl TenantKind {
    /// Display order of the tenant table: elastic, burst, resident, exclusive, unknown.
    #[must_use]
    pub const fn rank(self) -> u8 {
        match self {
            Self::Elastic => 0,
            Self::Burst => 1,
            Self::Resident => 2,
            Self::Exclusive => 3,
            Self::Unknown => 4,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Elastic => "elastic",
            Self::Resident => "resident",
            Self::Burst => "burst",
            Self::Exclusive => "exclusive",
            Self::Unknown => "?",
        }
    }
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Awake,
    Asleep,
    Stopped,
    Pending,
    #[default]
    #[serde(other)]
    Unknown,
}

impl Phase {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Awake => "awake",
            Self::Asleep => "asleep",
            Self::Stopped => "stopped",
            Self::Pending => "pending",
            Self::Unknown => "?",
        }
    }
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    SetLimit,
    Sleep,
    Wake,
    Start,
    Hold,
    #[default]
    #[serde(other)]
    Unknown,
}

impl StepKind {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::SetLimit => "set_limit",
            Self::Sleep => "sleep",
            Self::Wake => "wake",
            Self::Start => "start",
            Self::Hold => "hold",
            Self::Unknown => "?",
        }
    }
}

/// One card. Bytes; `used` is the driver's figure, `foreign` memory no tenant owns.
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Device {
    pub index: u32,
    pub total: u64,
    pub used: u64,
    pub margin: u64,
    pub foreign: u64,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Tenant {
    pub name: String,
    pub kind: TenantKind,
    pub gpu: u32,
    pub phase: Phase,
    pub request: u64,
    pub priority: i64,
    pub yields: Option<String>,
    pub needs: Vec<String>,
    pub measured: u64,
    pub kv_charged: u64,
    pub kv_limit: Option<u64>,
    /// Sablier session expiry, unix seconds.
    pub expires_at: Option<f64>,
}

/// A planned action (`plan`, `at` null) or one already taken (`recent`, with its `at`).
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Step {
    pub at: Option<f64>,
    pub kind: StepKind,
    pub tenant: String,
    pub detail: String,
}

/// The arbiter's state file, version 1; fields this build does not know are ignored.
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct ArbiterState {
    pub version: u32,
    pub at: f64,
    pub lead: bool,
    pub devices: Vec<Device>,
    pub tenants: Vec<Tenant>,
    pub plan: Vec<Step>,
    pub recent: Vec<Step>,
}

/// What the state file said the last time it changed.
#[derive(Clone, Debug)]
pub enum Reading {
    Missing(PathBuf),
    Broken(String),
    /// `seen` is the file's mtime in unix seconds: the staleness clock.
    Live {
        state: Box<ArbiterState>,
        seen: f64,
    },
}
