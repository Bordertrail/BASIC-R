//! AppleScript key names and their macOS virtual key codes, shared by layouts.
use std::ffi::{CStr, c_char};
fn code(name: &str) -> Option<u16> {
    Some(match name {
        "backquote" => 0x0032,
        "backslash" => 0x002a,
        "bracketLeft" => 0x0021,
        "bracketRight" => 0x001e,
        "comma" => 0x002b,
        "digit0" => 0x001d,
        "digit1" => 0x0012,
        "digit2" => 0x0013,
        "digit3" => 0x0014,
        "digit4" => 0x0015,
        "digit5" => 0x0017,
        "digit6" => 0x0016,
        "digit7" => 0x001a,
        "digit8" => 0x001c,
        "digit9" => 0x0019,
        "equal" => 0x0018,
        "intlBackslash" => 0x000a,
        "intlRo" => 0x005e,
        "intlYen" => 0x005d,
        "a" => 0x0000,
        "b" => 0x000b,
        "c" => 0x0008,
        "d" => 0x0002,
        "e" => 0x000e,
        "f" => 0x0003,
        "g" => 0x0005,
        "h" => 0x0004,
        "i" => 0x0022,
        "j" => 0x0026,
        "k" => 0x0028,
        "l" => 0x0025,
        "m" => 0x002e,
        "n" => 0x002d,
        "o" => 0x001f,
        "p" => 0x0023,
        "q" => 0x000c,
        "r" => 0x000f,
        "s" => 0x0001,
        "t" => 0x0011,
        "u" => 0x0020,
        "v" => 0x0009,
        "w" => 0x000d,
        "x" => 0x0007,
        "y" => 0x0010,
        "z" => 0x0006,
        "minus" => 0x001b,
        "period" => 0x002f,
        "quote" => 0x0027,
        "semicolon" => 0x0029,
        "slash" => 0x002c,
        "altLeft" => 0x003a,
        "altRight" => 0x003d,
        "backspace" => 0x0033,
        "capsLock" => 0x0039,
        "contextMenu" => 0x006e,
        "controlLeft" => 0x003b,
        "controlRight" => 0x003e,
        "enter" => 0x0024,
        "metaLeft" => 0x0037,
        "metaRight" => 0x0036,
        "shiftLeft" => 0x0038,
        "shiftRight" => 0x003c,
        "space" => 0x0031,
        "tab" => 0x0030,
        "delete" => 0x0075,
        "end" => 0x0077,
        "home" => 0x0073,
        "insert" => 0x0072,
        "pageDown" => 0x0079,
        "pageUp" => 0x0074,
        "arrowDown" => 0x007d,
        "arrowLeft" => 0x007b,
        "arrowRight" => 0x007c,
        "arrowUp" => 0x007e,
        "numLock" => 0x0047,
        "numpad0" => 0x0052,
        "numpad1" => 0x0053,
        "numpad2" => 0x0054,
        "numpad3" => 0x0055,
        "numpad4" => 0x0056,
        "numpad5" => 0x0057,
        "numpad6" => 0x0058,
        "numpad7" => 0x0059,
        "numpad8" => 0x005b,
        "numpad9" => 0x005c,
        "numpadAdd" => 0x0045,
        "numpadComma" => 0x005f,
        "numpadDecimal" => 0x0041,
        "numpadDivide" => 0x004b,
        "numpadEnter" => 0x004c,
        "numpadEqual" => 0x0051,
        "numpadMultiply" => 0x0043,
        "numpadSubtract" => 0x004e,
        "escape" => 0x0035,
        "f1" => 0x007a,
        "f2" => 0x0078,
        "f3" => 0x0063,
        "f4" => 0x0076,
        "f5" => 0x0060,
        "f6" => 0x0061,
        "f7" => 0x0062,
        "f8" => 0x0064,
        "f9" => 0x0065,
        "f10" => 0x006d,
        "f11" => 0x0067,
        "f12" => 0x006f,
        "f13" => 0x0069,
        "f14" => 0x006b,
        "f15" => 0x0071,
        "f16" => 0x006a,
        "f17" => 0x0040,
        "f18" => 0x004f,
        "f19" => 0x0050,
        "f20" => 0x005a,
        "audioVolumeDown" => 0x0049,
        "audioVolumeMute" => 0x004a,
        "audioVolumeUp" => 0x0048,
        _ => return None,
    })
}
fn modifiers(names: &str) -> Option<i32> {
    let mut flags = 0;
    for item in names.split(',').filter(|v| !v.is_empty()) {
        flags |= match item.trim().to_ascii_lowercase().as_str() {
            "shift" => 1,
            "control" => 2,
            "option" => 4,
            "command" => 8,
            _ => return None,
        };
    }
    Some(flags)
}
#[unsafe(no_mangle)]
extern "C" fn wb_script_key_name(name: *const c_char, mods: bool) -> i32 {
    if name.is_null() {
        return -1;
    }
    let Ok(name) = unsafe { CStr::from_ptr(name) }.to_str() else {
        return -1;
    };
    if mods {
        modifiers(name).unwrap_or(-1)
    } else {
        code(name).map_or(-1, i32::from)
    }
}
#[test]
fn modifier_and_physical_names() {
    assert_eq!(code("a"), Some(0));
    assert_eq!(code("enter"), Some(36));
    assert_eq!(code("bad"), None);
    assert_eq!(modifiers("Control, option,shift, COMMAND"), Some(15));
    assert_eq!(modifiers("shift,bad"), None);
}
