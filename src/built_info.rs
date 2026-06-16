include!(concat!(env!("OUT_DIR"), "/built.rs"));

pub fn print_info() {
    defmt::info!("Build Name: {}", PKG_NAME);
    defmt::info!("Build Version: {}", PKG_VERSION);

    defmt::info!("Target: {}", TARGET);
    defmt::info!("Profile: {}", PROFILE);
    defmt::info!("Built at: {}", BUILT_TIME_UTC);

    if let Some(hash) = GIT_COMMIT_HASH {
        defmt::info!("Git Commit: {}", hash);
    }
    if let Some(dirty) = GIT_DIRTY {
        defmt::info!("Git Dirty: {}", dirty);
    }
}
