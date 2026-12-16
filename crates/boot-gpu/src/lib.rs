//! Find the GPU the kernel says showed the boot display. On machines
//! without that information, topology can still suggest which GPU to
//! try for rendering. Both use sysfs without opening a DRM node.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub const NVIDIA: u16 = 0x10de;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gpu {
    /// The canonical sysfs device directory.
    pub device: PathBuf,
    pub vendor: u16,
    pub driver: Option<String>,
}

impl Gpu {
    fn read(device: &Path) -> Self {
        let vendor = fs::read_to_string(device.join("vendor")).ok().and_then(|v| u16::from_str_radix(v.trim().trim_start_matches("0x"), 16).ok()).unwrap_or(0);
        let driver = fs::read_link(device.join("driver")).ok().and_then(|d| d.file_name().map(|n| n.to_string_lossy().into_owned()));
        Self { device: device.to_owned(), vendor, driver }
    }

    pub fn is_nvidia(&self) -> bool {
        self.vendor == NVIDIA || self.driver.as_deref() == Some("nvidia")
    }

    pub fn render_node(&self) -> Option<PathBuf> {
        fs::read_dir(self.device.join("drm")).ok()?.flatten().map(|e| e.file_name()).filter(|name| numbered(name, "renderD")).min().map(|name| Path::new("/dev/dri").join(name))
    }

    pub fn is(&self, device: &Path) -> bool {
        device.canonicalize().is_ok_and(|d| d == self.device)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootMarker {
    Drm,
    Vga,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub gpu: Gpu,
    /// None for a rendering preference inferred from the topology.
    pub boot: Option<BootMarker>,
}

pub struct Card {
    pub path: PathBuf,
    pub device: PathBuf,
}

pub struct Inventory {
    pub cards: Vec<Card>,
    pub connectors: Vec<PathBuf>,
    pub choice: Option<Choice>,
}

fn numbered(name: &std::ffi::OsStr, prefix: &str) -> bool {
    name.to_str().and_then(|s| s.strip_prefix(prefix)).is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
}

fn yes(path: &Path) -> bool {
    fs::read_to_string(path).is_ok_and(|s| s.trim() == "1")
}

#[derive(Default)]
struct Device {
    cards: Vec<PathBuf>,
    boot_display: bool,
    boot_vga: Option<bool>,
}

impl Inventory {
    /// Read the DRM class once and look for affirmative boot markers.
    /// Read connector status only if the markers leave a choice.
    pub fn read(sys: &Path) -> Self {
        let mut devices = BTreeMap::<PathBuf, Device>::new();
        let mut cards = Vec::new();
        let mut connectors = Vec::new();
        for entry in fs::read_dir(sys.join("class/drm")).into_iter().flatten().flatten() {
            let path = entry.path();
            let name = entry.file_name();
            if numbered(&name, "card") {
                let Ok(device) = path.join("device").canonicalize() else { continue };
                let info = devices.entry(device.clone()).or_default();
                info.boot_display |= yes(&path.join("boot_display"));
                info.cards.push(path.clone());
                cards.push(Card { path, device });
            } else if name.to_str().and_then(|s| s.split_once('-')).is_some_and(|(card, _)| numbered(card.as_ref(), "card")) {
                connectors.push(path);
            }
        }
        cards.sort_by(|a, b| a.path.cmp(&b.path));
        connectors.sort();
        let choice = choose(sys, devices);
        Self { cards, connectors, choice }
    }
}

pub fn started_on(sys: &Path) -> Option<Choice> {
    Inventory::read(sys).choice
}

fn choose(sys: &Path, mut devices: BTreeMap<PathBuf, Device>) -> Option<Choice> {
    let mut drm_markers = devices.iter().filter(|(_, d)| d.boot_display);
    let drm = drm_markers.next().map(|(path, _)| path.clone());
    if drm_markers.next().is_some() {
        return None;
    }
    for (path, device) in &mut devices {
        device.boot_vga = fs::read_to_string(path.join("boot_vga")).ok().and_then(|s| match s.trim() {
            "0" => Some(false),
            "1" => Some(true),
            _ => None,
        });
    }
    // A positive legacy marker still counts on an unbound PCI device.
    for entry in fs::read_dir(sys.join("bus/pci/devices")).into_iter().flatten().flatten() {
        let path = entry.path();
        if yes(&path.join("boot_vga"))
            && let Ok(device) = path.canonicalize()
        {
            devices.entry(device).or_default().boot_vga = Some(true);
        }
    }
    let mut vga_markers = devices.iter().filter(|(_, d)| d.boot_vga == Some(true));
    let vga = vga_markers.next().map(|(path, _)| path);
    if vga_markers.next().is_some() {
        return None;
    }
    if let Some(path) = drm {
        if vga.is_some_and(|vga| *vga != path) {
            return None;
        }
        return Some(Choice { gpu: Gpu::read(&path), boot: Some(BootMarker::Drm) });
    }
    if let Some(path) = vga {
        return Some(Choice { gpu: Gpu::read(path), boot: Some(BootMarker::Vga) });
    }

    let mut eligible = devices.iter().filter(|(_, d)| d.boot_vga.is_none() && !d.cards.is_empty());
    let (first, second) = (eligible.next()?, eligible.next());
    let preference = |gpu| Some(Choice { gpu, boot: None });
    let Some(second) = second else { return preference(Gpu::read(first.0)) };

    let eligible = std::iter::once(first).chain(std::iter::once(second)).chain(eligible);
    let mut panel = eligible.clone().filter(|(_, d)| has_internal_panel(d));
    match (panel.next(), panel.next()) {
        (Some((device, _)), None) => return preference(Gpu::read(device)),
        (Some(_), Some(_)) => return None,
        _ => {}
    }
    let mut others = eligible.map(|(path, _)| Gpu::read(path)).filter(|g| !g.is_nvidia());
    match (others.next(), others.next()) {
        (Some(gpu), None) => preference(gpu),
        _ => None,
    }
}

fn has_internal_panel(device: &Device) -> bool {
    device.cards.iter().any(|card| {
        fs::read_dir(card).into_iter().flatten().flatten().any(|connector| {
            let name = connector.file_name();
            let kind = name.to_str().and_then(|s| s.split('-').nth(1));
            matches!(kind, Some("eDP" | "LVDS" | "DSI")) && fs::read_to_string(connector.path().join("status")).is_ok_and(|s| s.trim() == "connected")
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Sys(tempfile::TempDir);

    impl Sys {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir_all(dir.path().join("bus/pci/devices")).unwrap();
            fs::create_dir_all(dir.path().join("class/drm")).unwrap();
            Sys(dir)
        }

        fn path(&self) -> &Path {
            self.0.path()
        }

        /// A PCI GPU: its class, vendor, driver, `boot_vga` (None: no
        /// such file), its DRM card's number and connectors with their status.
        #[allow(clippy::too_many_arguments)]
        fn gpu(&self, address: &str, class: &str, vendor: &str, driver: &str, boot_vga: Option<&str>, card: u32, connectors: &[(&str, &str)]) -> PathBuf {
            let device = self.path().join("devices/pci0000:00").join(address);
            std::fs::create_dir_all(device.join(format!("drm/card{card}"))).unwrap();
            std::fs::create_dir_all(device.join(format!("drm/renderD{}", 128 + card))).unwrap();
            std::fs::write(device.join("class"), class).unwrap();
            std::fs::write(device.join("vendor"), vendor).unwrap();
            if let Some(b) = boot_vga {
                std::fs::write(device.join("boot_vga"), b).unwrap();
            }
            std::fs::create_dir_all(self.path().join("bus/pci/drivers").join(driver)).unwrap();
            std::os::unix::fs::symlink(self.path().join("bus/pci/drivers").join(driver), device.join("driver")).unwrap();
            std::os::unix::fs::symlink(&device, self.path().join("bus/pci/devices").join(address)).unwrap();
            let node = device.join(format!("drm/card{card}"));
            std::os::unix::fs::symlink(&device, node.join("device")).unwrap();
            std::os::unix::fs::symlink(&node, self.path().join("class/drm").join(format!("card{card}"))).unwrap();
            for (name, status) in connectors {
                let c = device.join(format!("drm/card{card}/card{card}-{name}"));
                std::fs::create_dir_all(&c).unwrap();
                std::fs::write(c.join("status"), status).unwrap();
            }
            device.canonicalize().unwrap()
        }
    }

    /// This laptop (2026-12-11): an AMD Radeon 890M, a "Display
    /// controller" with no `boot_vga`, drives the panel; an RTX 4060
    /// beside it says `0`. The AMD GPU, not none (none sent every kit
    /// app to the software renderer).
    #[test]
    fn a_display_controller_with_no_boot_vga_driving_the_panel() {
        let sys = Sys::new();
        let nvidia = sys.gpu("0000:c4:00.0", "0x030000", "0x10de", "nvidia", Some("0\n"), 1, &[("HDMI-A-1", "disconnected\n")]);
        let amd = sys.gpu("0000:c5:00.0", "0x038000", "0x1002", "amdgpu", None, 2, &[("DP-1", "disconnected\n"), ("eDP-1", "connected\n")]);
        let choice = started_on(sys.path()).unwrap();
        assert_eq!(choice.boot, None);
        let gpu = choice.gpu;
        assert_eq!((gpu.device.as_path(), gpu.driver.as_deref(), gpu.is_nvidia()), (amd.as_path(), Some("amdgpu"), false));
        assert_eq!(gpu.render_node(), Some("/dev/dri/renderD130".into()));
        assert!(!gpu.is(&nvidia));
        // The lid closed and a monitor on NVIDIA's HDMI: still the only one that isn't NVIDIA's.
        std::fs::write(amd.join("drm/card2/card2-eDP-1/status"), "disconnected\n").unwrap();
        std::fs::write(nvidia.join("drm/card1/card1-HDMI-A-1/status"), "connected\n").unwrap();
        assert!(started_on(sys.path()).unwrap().gpu.is(&amd));
    }

    #[test]
    fn drm_evidence_is_counted_by_device() {
        let sys = Sys::new();
        let amd = sys.gpu("0000:03:00.0", "0x038000", "0x1002", "amdgpu", Some("0"), 0, &[]);
        let intel = sys.gpu("0000:02:00.0", "0x030000", "0x8086", "xe", None, 1, &[("eDP-1", "connected")]);
        let alias = amd.join("drm/card2");
        fs::create_dir(&alias).unwrap();
        std::os::unix::fs::symlink(&amd, alias.join("device")).unwrap();
        std::os::unix::fs::symlink(&alias, sys.path().join("class/drm/card2")).unwrap();
        fs::write(amd.join("drm/card0/boot_display"), "1").unwrap();
        fs::write(alias.join("boot_display"), "1").unwrap();

        let choice = started_on(sys.path()).unwrap();
        assert_eq!(choice.boot, Some(BootMarker::Drm));
        assert_eq!(choice.gpu.device, amd);

        fs::write(intel.join("drm/card1/boot_display"), "1").unwrap();
        assert_eq!(started_on(sys.path()), None);
        fs::remove_file(intel.join("drm/card1/boot_display")).unwrap();
        fs::write(intel.join("boot_vga"), "1").unwrap();
        assert_eq!(started_on(sys.path()), None);
    }

    #[test]
    fn topology_does_not_override_negative_or_conflicting_evidence() {
        let sys = Sys::new();
        sys.gpu("0000:03:00.0", "0x030000", "0x1002", "amdgpu", Some("0"), 0, &[("eDP-1", "connected")]);
        let unbound = sys.path().join("bus/pci/devices/0000:00:02.0");
        fs::create_dir(&unbound).unwrap();
        fs::write(unbound.join("class"), "0x030000").unwrap();
        assert_eq!(started_on(sys.path()), None);
        fs::write(unbound.join("boot_vga"), "1").unwrap();
        let choice = started_on(sys.path()).unwrap();
        assert_eq!(choice.boot, Some(BootMarker::Vga));
        assert!(choice.gpu.is(&unbound));

        let sys = Sys::new();
        sys.gpu("0000:03:00.0", "0x030000", "0x1002", "amdgpu", None, 0, &[("eDP-1", "connected")]);
        sys.gpu("0000:04:00.0", "0x030000", "0x10de", "nvidia", None, 1, &[("eDP-2", "connected")]);
        assert_eq!(started_on(sys.path()), None);
    }

    /// What `boot_vga` says wins; two that say it, or two cards with
    /// nothing to tell them apart, are never guessed between.
    #[test]
    fn boot_vga_first_and_never_a_guess() {
        let sys = Sys::new();
        let intel = sys.gpu("0000:00:02.0", "0x030000", "0x8086", "xe", Some("1\n"), 0, &[("eDP-1", "connected\n")]);
        let nvidia = sys.gpu("0000:01:00.0", "0x030000", "0x10de", "nvidia", Some("0\n"), 1, &[]);
        assert!(started_on(sys.path()).unwrap().gpu.is(&intel));
        // A desktop whose firmware started on NVIDIA's card.
        std::fs::write(intel.join("boot_vga"), "0\n").unwrap();
        std::fs::write(nvidia.join("boot_vga"), "1\n").unwrap();
        assert!(started_on(sys.path()).unwrap().gpu.is(&nvidia));
        std::fs::write(intel.join("boot_vga"), "1\n").unwrap();
        assert_eq!(started_on(sys.path()), None);
        // Both say `0`: neither, though one isn't NVIDIA's and has the panel.
        std::fs::write(intel.join("boot_vga"), "0\n").unwrap();
        std::fs::write(nvidia.join("boot_vga"), "0\n").unwrap();
        assert_eq!(started_on(sys.path()), None);

        let sys = Sys::new();
        sys.gpu("0000:03:00.0", "0x030000", "0x1002", "amdgpu", None, 0, &[("DP-1", "connected\n")]);
        sys.gpu("0000:04:00.0", "0x030000", "0x1002", "amdgpu", None, 1, &[("DP-2", "connected\n")]);
        assert_eq!(started_on(sys.path()), None);
    }
}
