use crate::model::{BlockIoStats, PartitionInfo, SysfsInfo, TempSensor};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(target_os = "linux")]
use serde_json::Value;
#[cfg(target_os = "linux")]
use std::ffi::CString;
#[cfg(target_os = "linux")]
use std::process::Command;

#[derive(Debug, Clone)]
pub struct BlockDeviceBundle {
    pub block_name: String,
    pub smart_device_node: String,
    pub partitions: Vec<PartitionInfo>,
    pub sysfs: SysfsInfo,
    pub hwmon_sensors: Vec<TempSensor>,
}

#[cfg(target_os = "linux")]
pub fn collect_block_devices() -> HashMap<String, BlockDeviceBundle> {
    let mut map = HashMap::new();
    let lsblk_json = run_lsblk();
    let parsed = parse_lsblk_json(&lsblk_json);

    for entry in parsed {
        let block_name = entry.name.clone();
        if is_virtual_block(&block_name, &entry.part_type) {
            continue;
        }
        let smart_device_node = resolve_smart_device_node(&block_name);
        let (sysfs, hwmon_sensors) = read_sysfs_for_block(&block_name, entry.sysfs_base);

        let bundle = BlockDeviceBundle {
            block_name,
            smart_device_node: smart_device_node.clone(),
            partitions: entry.partitions,
            sysfs,
            hwmon_sensors,
        };
        map.entry(smart_device_node)
            .and_modify(|existing: &mut BlockDeviceBundle| {
                existing.partitions.extend(bundle.partitions.clone());
            })
            .or_insert(bundle);
    }

    // Fallback if lsblk wasn't available or missed a block device
    if map.is_empty()
        && let Ok(entries) = fs::read_dir("/sys/block")
    {
        for ent in entries.flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            if is_virtual_block(&name, "disk") {
                continue;
            }
            let smart_device_node = resolve_smart_device_node(&name);
            let (sysfs, hwmon_sensors) = read_sysfs_for_block(&name, SysfsInfo::default());
            map.insert(
                smart_device_node.clone(),
                BlockDeviceBundle {
                    block_name: name,
                    smart_device_node,
                    partitions: Vec::new(),
                    sysfs,
                    hwmon_sensors,
                },
            );
        }
    }

    map
}

pub fn is_raid_controller_dev_type(dev_type: &str) -> bool {
    let lower = dev_type.trim().to_ascii_lowercase();
    const RAID_PREFIXES: &[&str] = &[
        "megaraid", "3ware", "areca", "cciss", "aacraid", "hpt", "sssraid",
    ];
    lower.split('+').any(|seg| {
        let seg = seg.trim();
        RAID_PREFIXES.iter().any(|&p| {
            seg == p || seg.starts_with(&format!("{},", p)) || seg.starts_with(&format!("{}/", p))
        })
    })
}

/// Match a smartctl device node (`/dev/nvme0`, `/dev/nvme0n1`, `/dev/sda`, `/dev/pd0`, `\\.\PhysicalDrive0`)
/// to our bundle map.
pub fn find_bundle_for_device<'a>(
    bundles: &'a HashMap<String, BlockDeviceBundle>,
    device_node: &str,
) -> Option<&'a BlockDeviceBundle> {
    let is_win_phys = device_node.starts_with(r"\\.\PhysicalDrive")
        || device_node.starts_with(r"\\.\physicaldrive");
    if device_node.starts_with("/dev/bus/") || (!device_node.starts_with("/dev/") && !is_win_phys) {
        return None;
    }
    if let Some(b) = bundles.get(device_node) {
        return Some(b);
    }
    let short = device_node
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(device_node);
    let ctrl_short = nvme_controller_name(short);
    for b in bundles.values() {
        if b.block_name.eq_ignore_ascii_case(short) || b.smart_device_node == device_node {
            return Some(b);
        }
        if b.smart_device_node.rsplit(['/', '\\']).next() == Some(short) {
            return Some(b);
        }
        if let Some(ref c) = ctrl_short
            && nvme_controller_name(&b.block_name).as_deref() == Some(c.as_str())
        {
            return Some(b);
        }
    }
    None
}

/// Match a smartctl target `(device_node, dev_type)` to a block device bundle while
/// refusing to attach a generic block bundle to RAID controller passthrough targets
/// or `/dev/bus/*` character nodes.
pub fn find_bundle_for_smart_device<'a>(
    bundles: &'a HashMap<String, BlockDeviceBundle>,
    device_node: &str,
    dev_type: &str,
) -> Option<&'a BlockDeviceBundle> {
    if device_node.starts_with("/dev/bus/") || is_raid_controller_dev_type(dev_type) {
        return None;
    }
    find_bundle_for_device(bundles, device_node)
}

fn normalize_serial(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

pub fn parse_windows_drive_index(device_node: &str) -> Option<u32> {
    if let Some(rest) = device_node
        .strip_prefix(r"\\.\PhysicalDrive")
        .or_else(|| device_node.strip_prefix(r"\\.\physicaldrive"))
        .or_else(|| device_node.strip_prefix("/dev/pd"))
        && !rest.is_empty()
        && rest.chars().all(|c| c.is_ascii_digit())
    {
        return rest.parse::<u32>().ok();
    }
    if let Some(rest) = device_node.strip_prefix("/dev/sd")
        && rest.len() == 1
    {
        let b = rest.as_bytes()[0];
        if b.is_ascii_lowercase() {
            return Some((b - b'a') as u32);
        }
    }
    None
}

/// Extended bundle matcher used on Windows (or fallback) that matches by device node first,
/// then by normalized serial number, then by Windows physical drive index.
pub fn find_bundle_for_disk<'a>(
    bundles: &'a HashMap<String, BlockDeviceBundle>,
    device_node: &str,
    dev_type: &str,
    serial: Option<&str>,
) -> Option<&'a BlockDeviceBundle> {
    if device_node.starts_with("/dev/bus/") || is_raid_controller_dev_type(dev_type) {
        return None;
    }
    if let Some(b) = find_bundle_for_smart_device(bundles, device_node, dev_type) {
        return Some(b);
    }
    if let Some(ser) = serial {
        let norm = normalize_serial(ser);
        if norm.len() >= 4 {
            for b in bundles.values() {
                if let Some(ref b_ser) = b.sysfs.lsblk_serial
                    && normalize_serial(b_ser) == norm
                {
                    return Some(b);
                }
            }
        }
    }
    if let Some(idx) = parse_windows_drive_index(device_node) {
        let expected_block = format!("PhysicalDrive{}", idx);
        let expected_pd = format!("/dev/pd{}", idx);
        for b in bundles.values() {
            if b.block_name.eq_ignore_ascii_case(&expected_block)
                || b.smart_device_node == expected_pd
            {
                return Some(b);
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn is_virtual_block(name: &str, dev_type: &str) -> bool {
    name.starts_with("zram")
        || name.starts_with("loop")
        || name.starts_with("ram")
        || name.starts_with("dm-")
        || name.starts_with("md")
        || name.starts_with("sr")
        || name.starts_with("nbd")
        || (name.starts_with("fd") && name[2..].chars().all(|c| c.is_ascii_digit()))
        || (name.starts_with("mmcblk") && (name.contains("boot") || name.contains("rpmb")))
        || dev_type == "rom"
        || dev_type == "loop"
}

pub fn nvme_controller_name(block_name: &str) -> Option<String> {
    let rest = block_name.strip_prefix("nvme")?;
    let digits_len = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits_len == 0 {
        return None;
    }
    Some(block_name[..4 + digits_len].to_string())
}

#[cfg(target_os = "linux")]
fn resolve_smart_device_node(block_name: &str) -> String {
    if let Some(ctrl) = nvme_controller_name(block_name) {
        return format!("/dev/{}", ctrl);
    }
    format!("/dev/{}", block_name)
}

#[cfg(target_os = "linux")]
fn run_lsblk() -> String {
    let out = Command::new("lsblk")
        .env("LC_ALL", "C")
        .args([
            "-J",
            "-b",
            "-o",
            "NAME,TYPE,SIZE,MOUNTPOINTS,FSTYPE,MODEL,SERIAL,ROTA,TRAN,RM,RO,HOTPLUG,UUID,PARTLABEL,LABEL",
        ])
        .output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).to_string(),
        _ => String::new(),
    }
}

#[cfg(target_os = "linux")]
struct LsblkDisk {
    name: String,
    part_type: String,
    partitions: Vec<PartitionInfo>,
    sysfs_base: SysfsInfo,
}

#[cfg(target_os = "linux")]
fn parse_lsblk_json(json_str: &str) -> Vec<LsblkDisk> {
    let Ok(val) = serde_json::from_str::<Value>(json_str) else {
        return Vec::new();
    };
    let Some(arr) = val.get("blockdevices").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    arr.iter()
        .filter_map(|dev| {
            let name = dev.get("name")?.as_str()?.to_string();
            let part_type = dev
                .get("type")
                .and_then(|s| s.as_str())
                .unwrap_or("disk")
                .to_string();
            let sysfs_base = SysfsInfo {
                block_name: Some(name.clone()),
                lsblk_model: dev
                    .get("model")
                    .and_then(|s| s.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                lsblk_serial: dev
                    .get("serial")
                    .and_then(|s| s.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                lsblk_tran: dev
                    .get("tran")
                    .and_then(|s| s.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                lsblk_size_bytes: dev.get("size").and_then(json_size_u64),
                rotational: dev.get("rota").and_then(|b| b.as_bool()),
                removable: dev.get("rm").and_then(|b| b.as_bool()).unwrap_or(false),
                read_only: dev.get("ro").and_then(|b| b.as_bool()).unwrap_or(false),
                hotplug: dev
                    .get("hotplug")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(false),
                ..Default::default()
            };

            let mut partitions = parse_children(dev.get("children"));
            // Handle whole-disk formatted without partition table
            let top_mounts = parse_mountpoints(dev);
            if partitions.is_empty()
                && (!top_mounts.is_empty() || dev.get("fstype").and_then(|x| x.as_str()).is_some())
            {
                partitions.push(build_partition_info(dev, Vec::new()));
            }

            Some(LsblkDisk {
                name,
                part_type,
                partitions,
                sysfs_base,
            })
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn parse_children(children_val: Option<&Value>) -> Vec<PartitionInfo> {
    let Some(arr) = children_val.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    arr.iter()
        .map(|node| {
            let sub = parse_children(node.get("children"));
            build_partition_info(node, sub)
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn build_partition_info(node: &Value, children: Vec<PartitionInfo>) -> PartitionInfo {
    let name = node
        .get("name")
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .to_string();
    let path = format!("/dev/{}", name);
    let mountpoints = parse_mountpoints(node);

    let (fs_total_bytes, fs_used_bytes, fs_avail_bytes) = mountpoints
        .iter()
        .find(|m| m.starts_with('/'))
        .and_then(|mp| query_statvfs(mp))
        .map(|(t, u, a)| (Some(t), Some(u), Some(a)))
        .unwrap_or((None, None, None));

    PartitionInfo {
        name,
        path,
        part_type: node
            .get("type")
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string(),
        size_bytes: node.get("size").and_then(json_size_u64).unwrap_or(0),
        fstype: node
            .get("fstype")
            .and_then(|s| s.as_str())
            .map(str::to_string),
        label: node
            .get("label")
            .and_then(|s| s.as_str())
            .map(str::to_string),
        partlabel: node
            .get("partlabel")
            .and_then(|s| s.as_str())
            .map(str::to_string),
        uuid: node
            .get("uuid")
            .and_then(|s| s.as_str())
            .map(str::to_string),
        mountpoints,
        fs_total_bytes,
        fs_used_bytes,
        fs_avail_bytes,
        children,
    }
}

#[cfg(target_os = "linux")]
fn parse_mountpoints(node: &Value) -> Vec<String> {
    node.get("mountpoints")
        .and_then(|m| m.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(target_os = "linux")]
fn json_size_u64(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
}

#[cfg(target_os = "linux")]
fn query_statvfs(mountpoint: &str) -> Option<(u64, u64, u64)> {
    let c_path = CString::new(mountpoint).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
    if rc != 0 {
        return None;
    }
    let frsize = if stat.f_frsize > 0 {
        stat.f_frsize as u64
    } else {
        stat.f_bsize as u64
    };
    let total = (stat.f_blocks as u64).saturating_mul(frsize);
    let free = (stat.f_bfree as u64).saturating_mul(frsize);
    let avail = (stat.f_bavail as u64).saturating_mul(frsize);
    let used = total.saturating_sub(free);
    Some((total, used, avail))
}

#[cfg(target_os = "linux")]
fn read_sysfs_for_block(block_name: &str, mut info: SysfsInfo) -> (SysfsInfo, Vec<TempSensor>) {
    let block_dir = PathBuf::from("/sys/block").join(block_name);
    let queue_dir = block_dir.join("queue");
    let dev_dir = block_dir.join("device");
    let mut sensors = Vec::new();

    info.block_name = Some(block_name.to_string());
    if info.lsblk_size_bytes.is_none()
        && let Some(sectors) = read_u64(&block_dir.join("size"))
    {
        info.lsblk_size_bytes = Some(sectors * 512);
    }

    info.scheduler = read_trimmed(&queue_dir.join("scheduler"));
    if info.rotational.is_none() {
        info.rotational = read_u64(&queue_dir.join("rotational")).map(|v| v != 0);
    }
    info.logical_block_size = read_u64(&queue_dir.join("logical_block_size"));
    info.physical_block_size = read_u64(&queue_dir.join("physical_block_size"));
    info.hw_sector_size = read_u64(&queue_dir.join("hw_sector_size"));
    info.minimum_io_size = read_u64(&queue_dir.join("minimum_io_size"));
    info.optimal_io_size = read_u64(&queue_dir.join("optimal_io_size"));
    info.max_sectors_kb = read_u64(&queue_dir.join("max_sectors_kb"));
    info.read_ahead_kb = read_u64(&queue_dir.join("read_ahead_kb"));
    info.nr_requests = read_u64(&queue_dir.join("nr_requests"));
    info.discard_max_bytes = read_u64(&queue_dir.join("discard_max_bytes"));
    info.discard_granularity = read_u64(&queue_dir.join("discard_granularity"));
    info.write_cache = read_trimmed(&queue_dir.join("write_cache"));
    info.fua = read_u64(&queue_dir.join("fua")).map(|v| v != 0);
    info.zoned = read_trimmed(&queue_dir.join("zoned"));
    info.ncq_prio_supported = read_u64(&dev_dir.join("ncq_prio_supported")).map(|v| v != 0);
    info.queue_depth = read_u64(&dev_dir.join("queue_depth")).map(|v| v as u32);
    info.wwid =
        read_trimmed(&dev_dir.join("wwid")).or_else(|| read_trimmed(&block_dir.join("wwid")));

    if info.lsblk_model.is_none() {
        info.lsblk_model = read_trimmed(&dev_dir.join("model"));
    }
    if info.lsblk_serial.is_none() {
        info.lsblk_serial = read_trimmed(&dev_dir.join("serial"));
    }
    info.lsblk_firmware =
        read_trimmed(&dev_dir.join("firmware_rev")).or_else(|| read_trimmed(&dev_dir.join("rev")));
    info.vendor = read_trimmed(&dev_dir.join("vendor"));
    info.scsi_level = read_trimmed(&dev_dir.join("scsi_level"));

    if let Some(stat_str) = read_trimmed(&block_dir.join("stat")) {
        info.io_stats = parse_block_stat(&stat_str);
    }

    // NVMe controller sysfs
    if let Some(ctrl_name) = nvme_controller_name(block_name) {
        let nvme_ctrl = PathBuf::from("/sys/class/nvme").join(&ctrl_name);
        if nvme_ctrl.exists() {
            if info.lsblk_model.is_none() {
                info.lsblk_model = read_trimmed(&nvme_ctrl.join("model"));
            }
            if info.lsblk_serial.is_none() {
                info.lsblk_serial = read_trimmed(&nvme_ctrl.join("serial"));
            }
            if info.lsblk_firmware.is_none() {
                info.lsblk_firmware = read_trimmed(&nvme_ctrl.join("firmware_rev"));
            }
            info.nvme_transport = read_trimmed(&nvme_ctrl.join("transport"));
            info.nvme_state = read_trimmed(&nvme_ctrl.join("state"));
            info.nvme_cntlid = read_trimmed(&nvme_ctrl.join("cntlid"));
            info.nvme_subsysnqn = read_trimmed(&nvme_ctrl.join("subsysnqn"));
            info.nvme_queue_count = read_u64(&nvme_ctrl.join("queue_count")).map(|v| v as u32);
            info.nvme_sqsize = read_u64(&nvme_ctrl.join("sqsize")).map(|v| v as u32);
            info.nvme_hmb = read_trimmed(&nvme_ctrl.join("hmb"));

            let pci_dir = nvme_ctrl.join("device");
            read_pci_info(&pci_dir, &mut info);
            sensors.extend(read_hwmon_sensors(&nvme_ctrl));
        }
    } else {
        // Try reading SATA link speed if ATA device
        if let Ok(canon) = fs::canonicalize(&dev_dir)
            && let Some(sata_spd) = find_ata_link_speed(&canon)
        {
            info.sata_link_speed = Some(sata_spd);
        }
        sensors.extend(read_hwmon_sensors(&dev_dir));
    }

    (info, sensors)
}

#[cfg(target_os = "linux")]
fn read_pci_info(pci_dir: &Path, info: &mut SysfsInfo) {
    if let Ok(canon) = fs::canonicalize(pci_dir)
        && let Some(bdf) = canon.file_name().and_then(|s| s.to_str())
    {
        info.pci_bdf = Some(bdf.to_string());
    }
    info.pci_vendor_id = read_trimmed(&pci_dir.join("vendor"));
    info.pci_device_id = read_trimmed(&pci_dir.join("device"));
    info.pci_subsystem_vendor = read_trimmed(&pci_dir.join("subsystem_vendor"));
    info.pci_subsystem_device = read_trimmed(&pci_dir.join("subsystem_device"));
    info.current_link_speed = read_trimmed(&pci_dir.join("current_link_speed"));
    info.current_link_width = read_u64(&pci_dir.join("current_link_width")).map(|v| v as u32);
    info.max_link_speed = read_trimmed(&pci_dir.join("max_link_speed"));
    info.max_link_width = read_u64(&pci_dir.join("max_link_width")).map(|v| v as u32);
    info.numa_node = read_trimmed(&pci_dir.join("numa_node")).and_then(|s| s.parse().ok());
}

pub fn read_hwmon_sensors(base_dir: &Path) -> Vec<TempSensor> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(base_dir) else {
        return out;
    };
    for ent in entries.flatten() {
        let fname = ent.file_name().to_string_lossy().to_string();
        if !fname.starts_with("hwmon") {
            continue;
        }
        let path = ent.path();
        if fname == "hwmon" {
            // SCSI / drivetemp places hwmonN inside `<device>/hwmon/hwmonN/`
            if let Ok(sub_entries) = fs::read_dir(&path) {
                for sub in sub_entries.flatten() {
                    if sub.file_name().to_string_lossy().starts_with("hwmon") {
                        collect_hwmon_dir(&sub.path(), &mut out);
                    }
                }
            }
        } else {
            collect_hwmon_dir(&path, &mut out);
        }
    }
    out
}

fn collect_hwmon_dir(hwmon_dir: &Path, out: &mut Vec<TempSensor>) {
    for idx in 1..=16 {
        let input_path = hwmon_dir.join(format!("temp{}_input", idx));
        let Some(milli) = read_trimmed(&input_path).and_then(|s| s.parse::<i64>().ok()) else {
            continue;
        };
        let label = read_trimmed(&hwmon_dir.join(format!("temp{}_label", idx)))
            .unwrap_or_else(|| format!("Sensor {}", idx));
        let max_c = read_trimmed(&hwmon_dir.join(format!("temp{}_max", idx)))
            .and_then(|s| s.parse::<i64>().ok())
            .map(|m| m as f64 / 1000.0);
        let crit_c = read_trimmed(&hwmon_dir.join(format!("temp{}_crit", idx)))
            .and_then(|s| s.parse::<i64>().ok())
            .map(|m| m as f64 / 1000.0);
        out.push(TempSensor {
            label,
            celsius: milli as f64 / 1000.0,
            max_celsius: max_c,
            crit_celsius: crit_c,
        });
    }
}

pub fn find_ata_link_speed(scsi_dev_canon: &Path) -> Option<String> {
    find_ata_link_speed_with_class_dir(scsi_dev_canon, Path::new("/sys/class/ata_link"))
}

pub fn find_ata_link_speed_with_class_dir(
    scsi_dev_canon: &Path,
    ata_link_class_dir: &Path,
) -> Option<String> {
    // Inspect `<ancestor>/link*/ata_link/link*/sata_spd` first,
    // then fall back to `/sys/class/ata_link/linkN/sata_spd` based on `ataN`.
    for ancestor in scsi_dev_canon.ancestors() {
        if let Ok(entries) = fs::read_dir(ancestor) {
            let mut link_dirs: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|s| s.to_str())
                        .is_some_and(|n| n.starts_with("link"))
                })
                .collect();
            link_dirs.sort();
            for link_dir in link_dirs {
                let ata_link_sub = link_dir.join("ata_link");
                if let Ok(sub_entries) = fs::read_dir(&ata_link_sub) {
                    let mut inner_links: Vec<PathBuf> = sub_entries
                        .flatten()
                        .map(|e| e.path())
                        .filter(|p| {
                            p.file_name()
                                .and_then(|s| s.to_str())
                                .is_some_and(|n| n.starts_with("link"))
                        })
                        .collect();
                    inner_links.sort();
                    for inner in inner_links {
                        if let Some(spd) = read_valid_sata_spd(&inner.join("sata_spd")) {
                            return Some(spd);
                        }
                    }
                }
            }
        }

        let Some(name) = ancestor.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Some(num) = name.strip_prefix("ata")
            && !num.is_empty()
            && num.chars().all(|c| c.is_ascii_digit())
        {
            let link_path = ata_link_class_dir
                .join(format!("link{}", num))
                .join("sata_spd");
            if let Some(spd) = read_valid_sata_spd(&link_path) {
                return Some(spd);
            }
        }
    }
    None
}

fn read_valid_sata_spd(path: &Path) -> Option<String> {
    let spd = read_trimmed(path)?;
    if spd.is_empty() || spd == "<unknown>" {
        None
    } else {
        Some(spd)
    }
}

pub fn parse_block_stat(stat_str: &str) -> Option<BlockIoStats> {
    let vals: Vec<u64> = stat_str
        .split_whitespace()
        .filter_map(|s| s.parse::<u64>().ok())
        .collect();
    if vals.len() < 11 {
        return None;
    }
    Some(BlockIoStats {
        reads_completed: vals[0],
        reads_merged: vals[1],
        sectors_read: vals[2],
        read_time_ms: vals[3],
        writes_completed: vals[4],
        writes_merged: vals[5],
        sectors_written: vals[6],
        write_time_ms: vals[7],
        io_in_flight: vals[8],
        io_time_ms: vals[9],
        weighted_io_time_ms: vals[10],
        discards_completed: *vals.get(11).unwrap_or(&0),
        sectors_discarded: *vals.get(13).unwrap_or(&0),
    })
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

#[cfg(target_os = "linux")]
fn read_u64(path: &Path) -> Option<u64> {
    read_trimmed(path)?.parse::<u64>().ok()
}

#[cfg(target_os = "windows")]
pub fn collect_block_devices() -> HashMap<String, BlockDeviceBundle> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW, GetDriveTypeW,
        GetLogicalDriveStringsW, GetVolumeInformationW, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{
        IOCTL_DISK_GET_LENGTH_INFO, IOCTL_STORAGE_GET_DEVICE_NUMBER, IOCTL_STORAGE_QUERY_PROPERTY,
        PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR, STORAGE_DEVICE_NUMBER,
        STORAGE_PROPERTY_QUERY, StorageDeviceProperty,
    };

    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    const BUS_TYPE_SCSI: i32 = 1;
    const BUS_TYPE_ATAPI: i32 = 2;
    const BUS_TYPE_ATA: i32 = 3;
    const BUS_TYPE_USB: i32 = 7;
    const BUS_TYPE_RAID: i32 = 8;
    const BUS_TYPE_SAS: i32 = 10;
    const BUS_TYPE_SATA: i32 = 11;
    const BUS_TYPE_NVME: i32 = 17;

    fn to_wide_z(s: &str) -> Vec<u16> {
        OsString::from(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn read_c_str(buf: &[u8], offset: u32) -> Option<String> {
        if offset == 0 {
            return None;
        }
        let start = offset as usize;
        if start >= buf.len() {
            return None;
        }
        let end = buf[start..]
            .iter()
            .position(|&b| b == 0)
            .map(|p| start + p)
            .unwrap_or(buf.len());
        let s = String::from_utf8_lossy(&buf[start..end]).trim().to_string();
        if s.is_empty() { None } else { Some(s) }
    }

    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    let mut partitions_by_drive: HashMap<u32, Vec<PartitionInfo>> = HashMap::new();

    // 1. Enumerate logical drive letters (C:\, D:\, ...) and map each to its PhysicalDriveN
    let mut drives_buf = vec![0u16; 512];
    let needed =
        unsafe { GetLogicalDriveStringsW(drives_buf.len() as u32, drives_buf.as_mut_ptr()) };
    if needed > 0 && (needed as usize) <= drives_buf.len() {
        let slice = &drives_buf[..needed as usize];
        for root_w in slice.split(|&c| c == 0).filter(|s| !s.is_empty()) {
            let root_str = String::from_utf16_lossy(root_w);
            let mut root_z = root_w.to_vec();
            root_z.push(0);
            let dtype = unsafe { GetDriveTypeW(root_z.as_ptr()) };
            if dtype != DRIVE_FIXED && dtype != DRIVE_REMOVABLE {
                continue;
            }
            let letter = root_str.trim_end_matches('\\');
            let vol_path = to_wide_z(&format!(r"\\.\{}", letter));
            let vol_handle = unsafe {
                CreateFileW(
                    vol_path.as_ptr(),
                    0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                )
            };
            if vol_handle == INVALID_HANDLE_VALUE || vol_handle.is_null() {
                continue;
            }
            let _guard = HandleGuard(vol_handle);

            let mut dev_num: STORAGE_DEVICE_NUMBER = unsafe { std::mem::zeroed() };
            let mut returned: u32 = 0;
            let ok = unsafe {
                DeviceIoControl(
                    vol_handle,
                    IOCTL_STORAGE_GET_DEVICE_NUMBER,
                    std::ptr::null(),
                    0,
                    (&mut dev_num as *mut STORAGE_DEVICE_NUMBER).cast(),
                    std::mem::size_of::<STORAGE_DEVICE_NUMBER>() as u32,
                    &mut returned,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                continue;
            }

            let mut vol_name = [0u16; 261];
            let mut fs_name = [0u16; 261];
            let (label, fstype) = unsafe {
                if GetVolumeInformationW(
                    root_z.as_ptr(),
                    vol_name.as_mut_ptr(),
                    vol_name.len() as u32,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    fs_name.as_mut_ptr(),
                    fs_name.len() as u32,
                ) != 0
                {
                    let lbl = {
                        let len = vol_name.iter().position(|&c| c == 0).unwrap_or(0);
                        let s = String::from_utf16_lossy(&vol_name[..len])
                            .trim()
                            .to_string();
                        if s.is_empty() { None } else { Some(s) }
                    };
                    let fs = {
                        let len = fs_name.iter().position(|&c| c == 0).unwrap_or(0);
                        let s = String::from_utf16_lossy(&fs_name[..len]).trim().to_string();
                        if s.is_empty() { None } else { Some(s) }
                    };
                    (lbl, fs)
                } else {
                    (None, None)
                }
            };

            let mut avail_bytes: u64 = 0;
            let mut total_bytes: u64 = 0;
            let mut free_bytes: u64 = 0;
            let (fs_total, fs_used, fs_avail) = unsafe {
                if GetDiskFreeSpaceExW(
                    root_z.as_ptr(),
                    &mut avail_bytes,
                    &mut total_bytes,
                    &mut free_bytes,
                ) != 0
                {
                    (
                        Some(total_bytes),
                        Some(total_bytes.saturating_sub(free_bytes)),
                        Some(avail_bytes),
                    )
                } else {
                    (None, None, None)
                }
            };

            partitions_by_drive
                .entry(dev_num.DeviceNumber)
                .or_default()
                .push(PartitionInfo {
                    name: letter.to_string(),
                    path: format!(r"\\.\{}", letter),
                    part_type: "part".to_string(),
                    size_bytes: fs_total.unwrap_or(0),
                    fstype,
                    label,
                    partlabel: None,
                    uuid: None,
                    mountpoints: vec![root_str],
                    fs_total_bytes: fs_total,
                    fs_used_bytes: fs_used,
                    fs_avail_bytes: fs_avail,
                    children: Vec::new(),
                });
        }
    }

    // 2. Probe \\.\PhysicalDrive0 .. \\.\PhysicalDrive31
    let mut map = HashMap::new();
    for idx in 0..32u32 {
        let block_name = format!("PhysicalDrive{}", idx);
        let win_path = format!(r"\\.\{}", block_name);
        let wide_path = to_wide_z(&win_path);
        let handle = unsafe {
            CreateFileW(
                wide_path.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            continue;
        }
        let _guard = HandleGuard(handle);

        let mut query: STORAGE_PROPERTY_QUERY = unsafe { std::mem::zeroed() };
        query.PropertyId = StorageDeviceProperty;
        query.QueryType = PropertyStandardQuery;
        let mut out_buf = vec![0u8; 4096];
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_STORAGE_QUERY_PROPERTY,
                (&query as *const STORAGE_PROPERTY_QUERY).cast(),
                std::mem::size_of::<STORAGE_PROPERTY_QUERY>() as u32,
                out_buf.as_mut_ptr().cast(),
                out_buf.len() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };

        let mut sysfs = SysfsInfo {
            block_name: Some(block_name.clone()),
            ..Default::default()
        };

        if ok != 0 && (returned as usize) >= std::mem::size_of::<STORAGE_DEVICE_DESCRIPTOR>() {
            let desc = unsafe { &*(out_buf.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>()) };
            let slice = &out_buf[..(returned as usize).min(out_buf.len())];
            let vendor = read_c_str(slice, desc.VendorIdOffset);
            let product = read_c_str(slice, desc.ProductIdOffset);
            let rev = read_c_str(slice, desc.ProductRevisionOffset);
            let serial = read_c_str(slice, desc.SerialNumberOffset);

            sysfs.vendor = vendor.clone();
            sysfs.lsblk_model = match (vendor, product) {
                (Some(v), Some(p))
                    if !p.to_ascii_lowercase().starts_with(&v.to_ascii_lowercase()) =>
                {
                    Some(format!("{} {}", v, p))
                }
                (_, Some(p)) => Some(p),
                (Some(v), None) => Some(v),
                (None, None) => None,
            };
            sysfs.lsblk_firmware = rev;
            sysfs.lsblk_serial = serial;
            sysfs.removable = desc.RemovableMedia != 0;
            sysfs.hotplug = desc.BusType == BUS_TYPE_USB;
            sysfs.lsblk_tran = match desc.BusType {
                BUS_TYPE_NVME => Some("nvme".to_string()),
                BUS_TYPE_SATA | BUS_TYPE_ATA | BUS_TYPE_ATAPI => Some("sata".to_string()),
                BUS_TYPE_USB => Some("usb".to_string()),
                BUS_TYPE_SAS => Some("sas".to_string()),
                BUS_TYPE_SCSI => Some("scsi".to_string()),
                BUS_TYPE_RAID => Some("raid".to_string()),
                _ => None,
            };
        }

        let mut partitions = partitions_by_drive.remove(&idx).unwrap_or_default();
        partitions.sort_by(|a, b| a.name.cmp(&b.name));

        // Try reading physical disk length (works when elevated; falls back to partition sum)
        let read_handle = unsafe {
            CreateFileW(
                wide_path.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if read_handle != INVALID_HANDLE_VALUE && !read_handle.is_null() {
            let _read_guard = HandleGuard(read_handle);
            let mut disk_len: i64 = 0;
            let mut len_ret: u32 = 0;
            let len_ok = unsafe {
                DeviceIoControl(
                    read_handle,
                    IOCTL_DISK_GET_LENGTH_INFO,
                    std::ptr::null(),
                    0,
                    (&mut disk_len as *mut i64).cast(),
                    std::mem::size_of::<i64>() as u32,
                    &mut len_ret,
                    std::ptr::null_mut(),
                )
            };
            if len_ok != 0 && disk_len > 0 {
                sysfs.lsblk_size_bytes = Some(disk_len as u64);
            }
        }
        if sysfs.lsblk_size_bytes.is_none() && !partitions.is_empty() {
            let sum: u64 = partitions.iter().filter_map(|p| p.fs_total_bytes).sum();
            if sum > 0 {
                sysfs.lsblk_size_bytes = Some(sum);
            }
        }

        let smart_device_node = format!("/dev/pd{}", idx);
        map.insert(
            smart_device_node.clone(),
            BlockDeviceBundle {
                block_name,
                smart_device_node,
                partitions,
                sysfs,
                hwmon_sensors: Vec::new(),
            },
        );
    }

    map
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn collect_block_devices() -> HashMap<String, BlockDeviceBundle> {
    HashMap::new()
}
