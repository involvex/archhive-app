//! Schedule helpers for auto-recording live rooms (R40).

/// Parse `HH:MM` into minutes from midnight. Returns `None` when invalid.
pub fn parse_hhmm(raw: &str) -> Option<u32> {
    let (h, m) = raw.trim().split_once(':')?;
    let hour: u32 = h.parse().ok()?;
    let minute: u32 = m.parse().ok()?;
    if hour > 23 || minute > 59 {
        return None;
    }
    Some(hour * 60 + minute)
}

/// True when `now_mins` falls in `[start, end]`, including overnight windows.
pub fn in_record_window(now_mins: u32, start: &str, end: &str) -> bool {
    let Some(start) = parse_hhmm(start) else {
        return false;
    };
    let Some(end) = parse_hhmm(end) else {
        return false;
    };
    if start == end {
        return true;
    }
    if start < end {
        now_mins >= start && now_mins <= end
    } else {
        now_mins >= start || now_mins <= end
    }
}

/// Start a recording only when the room is online and this online session
/// has not already queued one.
pub fn should_start_recording(online: bool, already_recorded: bool) -> bool {
    online && !already_recorded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daytime_window_is_inclusive() {
        assert!(in_record_window(22 * 60, "21:00", "23:30"));
        assert!(!in_record_window(20 * 60, "21:00", "23:30"));
    }

    #[test]
    fn overnight_window_wraps_midnight() {
        assert!(in_record_window(23 * 60 + 30, "22:00", "02:00"));
        assert!(in_record_window(60, "22:00", "02:00"));
        assert!(!in_record_window(12 * 60, "22:00", "02:00"));
    }

    #[test]
    fn invalid_window_is_closed() {
        assert!(!in_record_window(0, "nope", "02:00"));
    }

    #[test]
    fn recording_starts_once_per_online_session() {
        assert!(should_start_recording(true, false));
        assert!(!should_start_recording(true, true));
        assert!(!should_start_recording(false, false));
        assert!(!should_start_recording(false, true));
    }
}
