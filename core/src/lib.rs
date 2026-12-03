//! PerchWin's core: everything that decides, nothing that draws or touches Windows.
//!
//! A port of Perch's `PerchCore` (github.com/asafofer/perch, MIT). Module names follow the Swift
//! originals so a fix upstream is easy to find and carry over:
//!
//! | here        | Perch                                  |
//! |-------------|----------------------------------------|
//! | `away`      | `ActivityMonitor.swift`, `WhileAway` (Transcript.swift) |
//! | `recap`     | `Transcript.swift` (`Recap.clip`, ...) |
//! | `agent`     | `Agent.swift`                          |
//! | `ask`       | `LiveStatus.swift` (`Ask`)             |
//! | `event`     | `LiveStatus.swift` (`HookEvent`)       |
//! | `live`      | `LiveStatus.swift` (`LiveStatus`)      |
//! | `desktop`   | `SessionScan.swift` (`DesktopSessions`)|
//! | `install`   | `HookServer.swift` (`HookInstaller`)   |
//! | `wire`, `server` | `HookServer.swift` (`HookServer`) |
//! | `hub`       | parts of `NotchController.swift`       |
//! | `place`     | `NotchPanel.swift` (where the panel sits: the notch there, the taskbar corner here) |

pub mod agent;
pub mod always;
pub mod away;
pub mod ask;
pub mod desktop;
pub mod event;
pub mod hub;
pub mod install;
pub mod live;
pub mod place;
pub mod recap;
pub mod server;
pub mod wire;

/// Milliseconds since the Unix epoch. Every time in the core is one of these, so tests can pass their own.
pub type Millis = u64;

pub fn now_ms() -> Millis {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
