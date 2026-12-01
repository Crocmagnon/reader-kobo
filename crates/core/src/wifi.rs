use serde::{Serialize, Deserialize};

/// Where the user wants the Wi-Fi radio: always on, switched on when something needs it, or never.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WifiMode {
    Always,
    #[default]
    OnDemand,
    Off,
}
