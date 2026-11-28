use crate::{platform::shell, platform};
use serde::Deserialize;
use std::path::PathBuf;

// Data ported from ZTools (MIT), a4d0459. See licenses/ZTools-MIT.txt.
#[derive(Deserialize)]
pub struct Setting {
    pub name: String,
    pub target: String,
    pub category: String,
    pub arguments: Option<String>,
    pub confirm: Option<String>,
    pub key: Option<String>,
    pub operation: Option<Operation>,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Operation {
    EmptyRecycleBin,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Launch {
    pub target: String,
    pub arguments: Option<String>,
    pub confirm: Option<String>,
    pub operation: Option<Operation>,
}

impl Launch {
    pub fn open(&self) -> Result<(), String> {
        match self.operation {
            Some(Operation::EmptyRecycleBin) => shell::empty_recycle_bin(),
            None => platform::open_with_arguments(&self.target, self.arguments.as_deref()),
        }
    }
}

pub fn is_settings_uri(target: &str) -> bool {
    target.starts_with("ms-settings:") || target.starts_with("ms-settings-connectabledevices:")
}

pub fn settings() -> impl Iterator<Item = (Setting, Launch)> {
    let system = platform::system();
    let windows = platform::windows();
    let terminal = platform::terminal_alias();
    let settings: Vec<Setting> = serde_json::from_str(include_str!("../../resources/windows-settings.json"))
        .expect("内置 Windows 设置目录格式无效");
    settings.into_iter().filter_map(move |setting| {
        let target = if is_settings_uri(&setting.target) || setting.target.starts_with("shell:") {
            setting.target.clone()
        } else {
            let path = match setting.target.to_ascii_lowercase().as_str() {
                "powershell.exe" => system.as_ref()?.join("WindowsPowerShell/v1.0/powershell.exe"),
                "wt.exe" => terminal.clone()?,
                executable => [system.as_ref(), windows.as_ref()]
                    .into_iter()
                    .flatten()
                    .map(|dir| {
                        let mut path = dir.join(executable);
                        if path.extension().is_none() {
                            path.set_extension("exe");
                        }
                        path
                    })
                    .find(|path| path.is_file())?,
            };
            if !path.is_file() {
                return None;
            }
            path.to_string_lossy().into_owned()
        };
        let launch = Launch {
            target,
            arguments: setting.arguments.clone(),
            confirm: setting.confirm.clone(),
            operation: setting.operation,
        };
        Some((setting, launch))
    })
}

#[derive(Clone)]
pub enum Command {
    LocalSearch,
    ClearRecent,
    StopPlugins,
    Lock,
    Sleep,
    ScreenCapture,
    WindowInfo,
    BlockWakeupApp,
    OpenTerminal { path: PathBuf, allow_file: bool },
}
