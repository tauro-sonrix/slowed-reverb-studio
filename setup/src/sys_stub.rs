// Nur für die Vorschau der Oberfläche außerhalb von Windows.
#![allow(dead_code)]
use std::path::{Path, PathBuf};
pub enum Fail { Running, Denied(PathBuf), Other(String) }
pub fn install(_: &Path, _: &[u8], _: &[u8], _: bool, _: bool) -> Result<(), Fail> { Ok(()) }
pub fn uninstall(_: &Path, _: bool) -> Result<(), Fail> { Ok(()) }
pub fn relaunch(_: &Path, _: bool) {}
pub fn remove_self(_: &Path) {}
pub fn installed_dir() -> Option<PathBuf> { None }
pub fn default_dir() -> PathBuf { r"C:\Users\Name\AppData\Local\Programs\Slowed Reverb Studio".into() }
pub fn first_settings(_: &str) {}
