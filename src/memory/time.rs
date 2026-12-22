//! Clock and calendar helpers. No time crate: civil date maths and the Windows UTC offset are done here.

use std::time::{Duration, Instant};

/// "Now", injected so tests can move time. `unix` is UTC seconds, `tz_min` the local offset from UTC.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    pub unix: i64,
    pub tz_min: i32,
    pub mono: Instant,
}

impl Now {
    pub fn system() -> Now {
        let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        Now { unix, tz_min: local_offset_minutes(), mono: Instant::now() }
    }
    pub fn at(unix: i64, tz_min: i32) -> Now {
        Now { unix, tz_min, mono: Instant::now() }
    }
    pub fn plus_secs(&self, s: i64) -> Now {
        Now { unix: self.unix + s, tz_min: self.tz_min, mono: if s >= 0 { self.mono + Duration::from_secs(s as u64) } else { self.mono } }
    }
    pub fn day(&self) -> i64 {
        local_day(self.unix, self.tz_min)
    }
}

pub const DAY: i64 = 86_400;

pub fn local_day(unix: i64, tz_min: i32) -> i64 {
    (unix + tz_min as i64 * 60).div_euclid(DAY)
}

pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y as i64 - 1 } else { y as i64 };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((if m <= 2 { y + 1 } else { y }) as i32, m, d)
}

/// 0 = Sunday.
pub fn weekday(day: i64) -> u32 {
    (day + 4).rem_euclid(7) as u32
}

pub const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
pub const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

pub fn fmt_day(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{} {} {} {}", WEEKDAYS[weekday(day) as usize], d, MONTHS[m as usize - 1], y)
}

pub fn fmt_clock(unix: i64, tz_min: i32) -> String {
    let s = (unix + tz_min as i64 * 60).rem_euclid(DAY);
    format!("{:02}:{:02}", s / 3600, (s % 3600) / 60)
}

#[cfg(windows)]
mod win {
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct SystemTime([u16; 8]);
    #[repr(C)]
    pub struct Tzi {
        pub bias: i32,
        pub std_name: [u16; 32],
        pub std_date: SystemTime,
        pub std_bias: i32,
        pub dst_name: [u16; 32],
        pub dst_date: SystemTime,
        pub dst_bias: i32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        pub fn GetTimeZoneInformation(p: *mut Tzi) -> u32;
    }
}

/// Minutes east of UTC right now (Windows: GetTimeZoneInformation). 0 when unknown.
pub fn local_offset_minutes() -> i32 {
    #[cfg(windows)]
    unsafe {
        let mut t: win::Tzi = std::mem::zeroed();
        let r = win::GetTimeZoneInformation(&mut t);
        if r == u32::MAX {
            return 0;
        }
        let extra = if r == 2 { t.dst_bias } else { t.std_bias };
        return -(t.bias + extra);
    }
    #[cfg(not(windows))]
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn civil_round_trip() {
        for d in [-1000i64, 0, 1, 19_000, 20_809, 30_000] {
            let (y, m, dd) = civil_from_days(d);
            assert_eq!(days_from_civil(y, m, dd), d);
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(weekday(0), 4); // Thursday
        assert_eq!(civil_from_days(days_from_civil(2026, 12, 22)), (2026, 12, 22));
        assert_eq!(WEEKDAYS[weekday(days_from_civil(2026, 12, 22)) as usize], "Tuesday");
    }
    #[test]
    fn local_day_crosses_midnight_with_offset() {
        let utc_2330 = days_from_civil(2026, 12, 21) * DAY + 23 * 3600 + 30 * 60;
        assert_eq!(local_day(utc_2330, 0), days_from_civil(2026, 12, 21));
        assert_eq!(local_day(utc_2330, 300), days_from_civil(2026, 12, 22)); // UTC+5
        assert_eq!(local_day(utc_2330, -300), days_from_civil(2026, 12, 21));
        assert_eq!(fmt_clock(utc_2330, 300), "04:30");
        assert_eq!(fmt_day(days_from_civil(2026, 12, 22)), "Tuesday 22 December 2026");
    }
    #[test]
    fn system_offset_is_sane() {
        assert!(local_offset_minutes().abs() <= 14 * 60);
    }
}
