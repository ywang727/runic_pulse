#![no_std]

pub mod built_info;
pub mod utils;

#[cfg(target_arch = "arm")]
pub mod resource;

#[cfg(target_arch = "arm")]
pub mod tasks;
