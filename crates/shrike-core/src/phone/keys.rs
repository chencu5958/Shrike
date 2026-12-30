//! Phone navigation keys: the action bits an app screen receives, the Win32
//! virtual-key map (`shrike.phone.app(..., { keys })`) and the per-app mode.


/// Navigation keys an app screen can be sent (`shrike.phone.keys()`), as bits
/// in [`PhoneShared::keys`].
pub const KEY_UP: u32 = 1 << 0;
pub const KEY_DOWN: u32 = 1 << 1;
pub const KEY_LEFT: u32 = 1 << 2;
pub const KEY_RIGHT: u32 = 1 << 3;
pub const KEY_ACCEPT: u32 = 1 << 4;
pub const KEY_BACK: u32 = 1 << 5;

/// Navigation actions in bit order (index into [`KeyMap::vk`]).
pub const ACTION_COUNT: usize = 6;

/// A Win32 virtual-key code that means "no key".
pub const VK_UNBOUND: u32 = 0;

/// One Win32 virtual-key code per navigation action, indexed by action bit:
/// `[up, down, left, right, accept, back]`. [`VK_UNBOUND`] leaves the action
/// without a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyMap {
    pub vk: [u32; ACTION_COUNT],
}

impl KeyMap {
    /// The phone's own navigation keys: arrows + Enter. Back stays unbound
    /// (Esc is the game's pause key and cannot be taken from it).
    pub const DEFAULT: KeyMap = KeyMap {
        vk: [0x26, 0x28, 0x25, 0x27, 0x0D, VK_UNBOUND],
    };

    pub fn new(vk: [u32; ACTION_COUNT]) -> Self {
        Self { vk }
    }

    /// The action bit a key press produces, if the map binds that key.
    pub fn action(&self, vk: u32) -> Option<u32> {
        if vk == VK_UNBOUND {
            return None;
        }
        self.vk.iter().position(|code| *code == vk).map(|i| 1 << i)
    }
}

impl Default for KeyMap {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The keyboard keys a text field takes as typed characters
/// (`shrike.phone.text()`): Backspace, Space, the digits, the letters, the
/// US punctuation keys, and the numpad keys that type a character (digits,
/// decimal point, `/ * - +`).
pub const TYPED_KEYS: [u32; 64] = [
    0x08, 0x20, // Backspace, Space
    0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, // 0-9
    0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D, // A-M
    0x4E, 0x4F, 0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, // N-Z
    0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xC0, // ; = , - . / `
    0xDB, 0xDC, 0xDD, 0xDE, // [ \ ] '
    0x60, 0x61, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, // numpad 0-9
    0x6A, 0x6B, 0x6D, 0x6E, 0x6F, // numpad * + - . /
];

/// What an app screen does with the phone's keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppKeys {
    /// The app takes the phone's navigation keys: while its screen is on the
    /// glass the game's own phone controls are switched off and the presses
    /// reach the app through `shrike.phone.keys()`.
    App(KeyMap),
    /// The phone's own navigation is left alone and the app gets no keys.
    Game,
}

impl Default for AppKeys {
    fn default() -> Self {
        Self::App(KeyMap::DEFAULT)
    }
}
