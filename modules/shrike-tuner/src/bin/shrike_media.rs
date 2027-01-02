//! shrike_media.exe: the process that owns one app's media session (its name
//! and icon come from this exe's resources and its AUMID), serving the tuner
//! module over a local socket.
//!
//! Arguments: the first is the module process's id (`watch_parent` exits when
//! that process is gone), the second the app this process publishes for —
//! each app gets its own process, because a process AUMID can be set only
//! once. Without arguments the helper runs unwatched as "Shrike Media".

fn main() {
    srk_tuner::platform::windows::publish::serve();
}
