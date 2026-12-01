use std::{
    mem::{size_of, zeroed},
    ptr::null_mut,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
};
use windows_sys::Win32::{
    Foundation::{ERROR_SUCCESS, SYSTEMTIME},
    Storage::FileSystem::*,
    System::{
        Registry::*, SystemInformation::*, Threading::GetActiveProcessorCount,
        WindowsProgramming::GetComputerNameW,
    },
};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub fn from_wide(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())])
        .trim()
        .into()
}

#[derive(Clone)]
pub struct Row {
    pub label: &'static str,
    pub value: String,
    pub detail: String,
}
impl Row {
    fn new(label: &'static str, value: String, detail: String) -> Self {
        Self {
            label,
            value: if value.is_empty() {
                "Нет данных".into()
            } else {
                value
            },
            detail,
        }
    }
    pub fn line(&self) -> String {
        format!("{}: {}", self.label, self.value)
    }
}

pub struct Snapshot {
    pub host: String,
    pub time: String,
    pub rows: Vec<Row>,
}
impl Snapshot {
    pub fn report(&self) -> String {
        let mut text = format!("PC Specs Checker\r\n{}  /  {}\r\n", self.host, self.time);
        for row in &self.rows {
            text.push_str(&format!("\r\n{}\r\n", row.line()));
            if !row.detail.is_empty() {
                text.push_str(&format!("  {}\r\n", row.detail));
            }
        }
        text
    }
}
fn registry(key: &str, name: &str) -> String {
    let (key, name) = (wide(key), wide(name));
    let mut bytes = 0;
    unsafe {
        if RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            &mut bytes,
        ) != ERROR_SUCCESS
        {
            return String::new();
        }
        let mut buf = vec![0u16; bytes as usize / 2 + 1];
        if RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut bytes,
        ) != ERROR_SUCCESS
        {
            return String::new();
        }
        from_wide(&buf)
    }
}
fn capacity(bytes: u64) -> String {
    let large = bytes >= 1 << 40;
    let div = if large { 1u64 << 40 } else { 1u64 << 30 };
    let val = format!("{:.1}", bytes as f64 / div as f64);
    format!(
        "{} {}",
        val.trim_end_matches(".0").replace('.', ","),
        if large { "ТиБ" } else { "ГиБ" }
    )
}
fn group(parts: &[String]) -> String {
    parts
        .iter()
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("   ·   ")
}
fn cores() -> Option<usize> {
    let mut len = 0;
    unsafe {
        GetLogicalProcessorInformationEx(RelationProcessorCore, null_mut(), &mut len);
    }
    if len == 0 {
        return None;
    }
    let mut words = vec![0u64; (len as usize).div_ceil(8)];
    if unsafe {
        GetLogicalProcessorInformationEx(RelationProcessorCore, words.as_mut_ptr().cast(), &mut len)
    } == 0
    {
        return None;
    }
    let data = unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), len as usize) };
    let mut rest = data;
    let mut count = 0;
    while !rest.is_empty() {
        let bytes = u32::from_ne_bytes(rest.get(4..8)?.try_into().ok()?) as usize;
        if bytes < 8 {
            return None;
        }
        rest = rest.get(bytes..)?;
        count += 1;
    }
    (count > 0).then_some(count)
}
fn gpus() -> Vec<Row> {
    let mut rows = Vec::new();
    unsafe {
        if let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() {
            let mut index = 0;
            while let Ok(adapter) = factory.EnumAdapters1(index) {
                index += 1;
                if let Ok(desc) = adapter.GetDesc1() {
                    if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                        continue;
                    }
                    let vram = if desc.DedicatedVideoMemory > 0 {
                        format!(
                            "Выделенная видеопамять: {}",
                            capacity(desc.DedicatedVideoMemory as u64)
                        )
                    } else {
                        String::new()
                    };
                    rows.push(Row::new("Видеокарта", from_wide(&desc.Description), vram));
                }
            }
        }
    }
    if rows.is_empty() {
        rows.push(Row::new("Видеокарта", String::new(), String::new()));
    }
    rows
}
fn volumes() -> Vec<Row> {
    let mut rows = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let drive = format!("{}:", char::from(b'A' + i));
        let root = wide(&format!("{drive}\\"));
        if unsafe { GetDriveTypeW(root.as_ptr()) } != 3 {
            continue;
        }
        let (mut label, mut fs) = ([0; 256], [0; 64]);
        let (mut total, mut avail) = (0, 0);
        unsafe {
            GetVolumeInformationW(
                root.as_ptr(),
                label.as_mut_ptr(),
                256,
                null_mut(),
                null_mut(),
                null_mut(),
                fs.as_mut_ptr(),
                64,
            );
        }
        let space =
            if unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut avail, &mut total, null_mut()) }
                != 0
            {
                format!(
                    "{} всего   ·   {} доступно",
                    capacity(total),
                    capacity(avail)
                )
            } else {
                String::new()
            };
        rows.push(Row::new(
            "Том",
            group(&[drive, from_wide(&label)]),
            group(&[space, from_wide(&fs)]),
        ));
    }
    if rows.is_empty() {
        rows.push(Row::new("Тома", String::new(), String::new()));
    }
    rows
}

pub fn inspect() -> Snapshot {
    let model = registry(
        r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
        "ProcessorNameString",
    );
    let threads = unsafe { GetActiveProcessorCount(u16::MAX) };
    let mut rows = vec![Row::new(
        "Процессор",
        model,
        group(&[
            cores().map(|n| format!("Ядра: {n}")).unwrap_or_default(),
            (threads > 0)
                .then(|| format!("Логические процессоры: {threads}"))
                .unwrap_or_default(),
        ]),
    )];
    rows.extend(gpus());
    let mut mem: MEMORYSTATUSEX = unsafe { zeroed() };
    mem.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    let memory = if unsafe { GlobalMemoryStatusEx(&mut mem) } != 0 {
        Row::new(
            "Оперативная память",
            capacity(mem.ullTotalPhys),
            format!("{} доступно", capacity(mem.ullAvailPhys)),
        )
    } else {
        Row::new("Оперативная память", String::new(), String::new())
    };
    rows.push(memory);
    let board = |name| {
        let s = registry(r"HARDWARE\DESCRIPTION\System\BIOS", name);
        if [
            "Default string",
            "To be filled by O.E.M.",
            "Base Board Product Name",
            "None",
        ]
        .iter()
        .any(|p| s.eq_ignore_ascii_case(p))
        {
            String::new()
        } else {
            s
        }
    };
    let model = board("BaseBoardProduct");
    let vendor = board("BaseBoardManufacturer");
    rows.push(if model.is_empty() {
        Row::new("Системная плата", vendor, String::new())
    } else {
        Row::new("Системная плата", model, vendor)
    });
    rows.extend(volumes());
    let os = |name| registry(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", name);
    let mut name = os("ProductName");
    let build = os("CurrentBuildNumber");
    if name.starts_with("Windows 10") && build.parse::<u32>().unwrap_or(0) >= 22000 {
        name = name.replacen("Windows 10", "Windows 11", 1);
    }
    rows.push(Row::new(
        "Система",
        name,
        group(&[
            os("DisplayVersion"),
            if build.is_empty() {
                String::new()
            } else {
                format!("Сборка {build}")
            },
        ]),
    ));
    let mut host = [0; 256];
    let mut length = host.len() as u32;
    let host = if unsafe { GetComputerNameW(host.as_mut_ptr(), &mut length) } != 0 {
        from_wide(&host)
    } else {
        "Локальный компьютер".into()
    };
    let mut t: SYSTEMTIME = unsafe { zeroed() };
    unsafe {
        GetLocalTime(&mut t);
    }
    Snapshot {
        host,
        time: format!(
            "{:02}.{:02}.{} {:02}:{:02}:{:02}",
            t.wDay, t.wMonth, t.wYear, t.wHour, t.wMinute, t.wSecond
        ),
        rows,
    }
}
