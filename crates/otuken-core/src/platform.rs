use crate::model::{PlatformInfo, PlatformKind};

/// Platform-specific behavior abstraction for macOS, Linux, and Windows.
pub trait Platform {
    fn kind(&self) -> PlatformKind;
    fn default_package_manager(&self) -> &'static str;
}

#[derive(Debug, Default)]
pub struct MacOsPlatform;

impl Platform for MacOsPlatform {
    fn kind(&self) -> PlatformKind {
        PlatformKind::MacOs
    }

    fn default_package_manager(&self) -> &'static str {
        "brew"
    }
}

#[derive(Debug, Default)]
pub struct LinuxPlatform;

impl Platform for LinuxPlatform {
    fn kind(&self) -> PlatformKind {
        PlatformKind::Linux
    }

    fn default_package_manager(&self) -> &'static str {
        "apt"
    }
}

#[derive(Debug, Default)]
pub struct WindowsPlatform;

impl Platform for WindowsPlatform {
    fn kind(&self) -> PlatformKind {
        PlatformKind::Windows
    }

    fn default_package_manager(&self) -> &'static str {
        "winget"
    }
}

/// Return metadata for the current host platform.
#[must_use]
pub fn detect() -> PlatformInfo {
    PlatformInfo {
        os: PlatformKind::current(),
        arch: std::env::consts::ARCH.to_string(),
        home_dir: dirs::home_dir().map(|p| p.display().to_string()),
    }
}

/// Return a boxed platform adapter for the current host OS.
#[must_use]
pub fn current_adapter() -> Box<dyn Platform> {
    match PlatformKind::current() {
        PlatformKind::MacOs => Box::new(MacOsPlatform),
        PlatformKind::Linux => Box::new(LinuxPlatform),
        PlatformKind::Windows => Box::new(WindowsPlatform),
    }
}
