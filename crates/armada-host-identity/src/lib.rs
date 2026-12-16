#![no_std]

/// The account, executable and unit installed by Armada's dedicated host setup.
pub const DEFAULT_HOST_USER: &str = "olo-agent-armada";
pub const INSTALL_BIN_PATH: &str = "/usr/local/bin/olo-armadad";
pub const SERVICE_NAME: &str = "olo-armadad.service";

/// The group provider and socket used to check an Armada run's sudo grant.
pub const ELEVATION_GROUP: &str = "olo-armada-elevation";
pub const ELEVATION_SOCKET_PATH: &str = "/run/olo-armada-elevation/control.sock";
pub const ELEVATION_QUERY_TIMEOUT_MS: i32 = 250;
