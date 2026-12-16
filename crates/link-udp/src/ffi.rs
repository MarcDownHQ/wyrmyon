//! The C interface: `include/wyrmyon_link_udp.h`. Every function may be called from any thread; a bridge is
//! freed by `wyrmyon_udp_close` and never used after.

use std::ffi::{CStr, c_char, c_int};

use crate::{Bridge, Phase, Settings};

fn text(pointer: *const c_char) -> Option<String> {
    if pointer.is_null() {
        return None;
    }
    // SAFETY: the caller passes a NUL-terminated string (the header's contract).
    unsafe { CStr::from_ptr(pointer) }
        .to_str()
        .ok()
        .map(str::to_owned)
}

/// Copies `value` into `out` (`capacity` bytes, NUL-terminated, cut on a character boundary). Returns the bytes
/// the whole value needs, without the NUL.
fn copy_out(value: &str, out: *mut c_char, capacity: usize) -> usize {
    if !out.is_null() && capacity > 0 {
        let mut end = value.len().min(capacity - 1);
        while !value.is_char_boundary(end) {
            end -= 1;
        }
        // SAFETY: `out` holds `capacity` bytes (the header's contract) and `end < capacity`.
        unsafe {
            std::ptr::copy_nonoverlapping(value.as_ptr(), out.cast::<u8>(), end);
            *out.add(end) = 0;
        }
    }
    value.len()
}

/// The public servers, unless `WYRMYON_RELAY_URL` names another mailbox or `WYRMYON_IROH_RELAYS` other relays (as
/// for the CLI): an app's tests run without the public servers that way.
fn settings(appid: *const c_char, app: *const c_char) -> Option<Settings> {
    let mut settings = Settings::new(&text(appid)?, &text(app)?);
    if let Some(url) = std::env::var("WYRMYON_RELAY_URL")
        .ok()
        .filter(|u| !u.is_empty())
    {
        settings.relay_url = url;
    }
    if let Some(relays) = std::env::var("WYRMYON_IROH_RELAYS")
        .ok()
        .and_then(|r| r.parse().ok())
    {
        settings.iroh_relays = relays;
    }
    Some(settings)
}

/// A host on a fresh code; followers' datagrams go to 127.0.0.1:`port`. Null when an argument is missing or the
/// threads could not start.
#[unsafe(no_mangle)]
pub extern "C" fn wyrmyon_udp_host(
    appid: *const c_char,
    app: *const c_char,
    port: u16,
) -> *mut Bridge {
    settings(appid, app)
        .and_then(|settings| Bridge::host(settings, 2, port).ok())
        .map_or(std::ptr::null_mut(), |bridge| {
            Box::into_raw(Box::new(bridge))
        })
}

/// A follower of the host with this code. Null when an argument is missing or the code is not one, with why in
/// `error` (`capacity` bytes) when it is not null.
#[unsafe(no_mangle)]
pub extern "C" fn wyrmyon_udp_join(
    appid: *const c_char,
    app: *const c_char,
    code: *const c_char,
    error: *mut c_char,
    capacity: usize,
) -> *mut Bridge {
    let (Some(settings), Some(code)) = (settings(appid, app), text(code)) else {
        copy_out("Missing argument", error, capacity);
        return std::ptr::null_mut();
    };
    match Bridge::join(settings, &code) {
        Ok(bridge) => Box::into_raw(Box::new(bridge)),
        Err(why) => {
            copy_out(&why, error, capacity);
            std::ptr::null_mut()
        }
    }
}

/// # Safety
/// `bridge` is null or a live bridge from `wyrmyon_udp_host` / `wyrmyon_udp_join`.
unsafe fn get<'a>(bridge: *const Bridge) -> Option<&'a Bridge> {
    // SAFETY: the caller's contract.
    unsafe { bridge.as_ref() }
}

/// The host's code into `out`; its length (0 for a follower).
///
/// # Safety
/// `bridge` is null or live; `out` holds `capacity` bytes or is null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wyrmyon_udp_code(
    bridge: *const Bridge,
    out: *mut c_char,
    capacity: usize,
) -> usize {
    // SAFETY: the caller's contract.
    let code = unsafe { get(bridge) }.and_then(Bridge::code).unwrap_or("");
    copy_out(code, out, capacity)
}

/// A follower's local port once linked (0 before, and for a host).
///
/// # Safety
/// `bridge` is null or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wyrmyon_udp_port(bridge: *const Bridge) -> u16 {
    // SAFETY: the caller's contract.
    unsafe { get(bridge) }.map_or(0, Bridge::port)
}

/// 0 waiting, 1 linked, -1 ended. `linked`: channels up; `relayed`: 1 when one goes through a relay; the last news
/// into `text`. Any out pointer may be null.
///
/// # Safety
/// `bridge` is null or live; the out pointers are null or valid, `text` holding `capacity` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wyrmyon_udp_status(
    bridge: *const Bridge,
    linked: *mut c_int,
    relayed: *mut c_int,
    text: *mut c_char,
    capacity: usize,
) -> c_int {
    // SAFETY: the caller's contract.
    let Some(bridge) = (unsafe { get(bridge) }) else {
        return -1;
    };
    let status = bridge.status();
    // SAFETY: the caller's contract.
    unsafe {
        if !linked.is_null() {
            *linked = c_int::try_from(status.linked).unwrap_or(c_int::MAX);
        }
        if !relayed.is_null() {
            *relayed = c_int::from(status.relayed);
        }
    }
    copy_out(&status.text, text, capacity);
    match status.phase {
        Phase::Waiting => 0,
        Phase::Linked => 1,
        Phase::Ended => -1,
    }
}

/// Ends the bridge and frees it.
///
/// # Safety
/// `bridge` is null or live, and not used after.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wyrmyon_udp_close(bridge: *mut Bridge) {
    if !bridge.is_null() {
        // SAFETY: the caller's contract: it came from Box::into_raw and is closed once.
        drop(unsafe { Box::from_raw(bridge) });
    }
}

#[cfg(test)]
mod tests {
    use super::copy_out;

    #[test]
    fn a_cut_value_ends_on_a_character_boundary_and_says_its_whole_length() {
        let mut out = [1 as std::ffi::c_char; 4];
        // "é" is two bytes: three bytes of room take "a" and "é", not half of the second "é".
        assert_eq!(copy_out("aéé", out.as_mut_ptr(), 4), 5);
        // SAFETY: copy_out NUL-terminates it.
        let cut = unsafe { std::ffi::CStr::from_ptr(out.as_ptr()) };
        assert_eq!(cut.to_str().unwrap(), "aé");
        assert_eq!(copy_out("aéé", out.as_mut_ptr(), 3), 5);
        // SAFETY: as above.
        assert_eq!(
            unsafe { std::ffi::CStr::from_ptr(out.as_ptr()) }
                .to_str()
                .unwrap(),
            "a"
        );
        assert_eq!(copy_out("value", std::ptr::null_mut(), 8), 5);
    }
}
