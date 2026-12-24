//! Stands in for remote.rs in a build without the `remote` feature: no job ever comes from a phone, nothing
//! listens, and pairing data on disk is left alone.
pub fn begin_job() {}

pub fn job_active() -> bool {
    false
}

pub fn take_job_device() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn old_settings_load_and_no_job_is_a_phone_job() {
        let s = crate::settings::Settings::from_toml("remote_port = 9443\n").unwrap();
        assert_eq!(s.remote_port, 9443);
        super::begin_job();
        assert!(!super::job_active() && super::take_job_device().is_none());
    }
}
