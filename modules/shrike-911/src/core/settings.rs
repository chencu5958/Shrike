//! The switches the 911 app exposes and their defaults (the old Lua
//! `core.DEFAULT_OPT`).

pub const SETTINGS: [(&str, bool); 15] = [
    ("wanted", true),
    ("assault", true),
    ("exempt", true),
    ("bystander", true),
    ("kneel", true),
    ("hose", true),
    ("cannon", true),
    ("k9", true),
    ("tow", true),
    ("tow_fixed", true),
    ("auto_ems", true),
    ("auto_fire", true),
    ("coast_guard", true),
    ("tank", false),
    ("john_wick", false),
];
