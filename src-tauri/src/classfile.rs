use std::collections::HashMap;

/// Minimal Java `.class` file parser that extracts `public static final String` fields
/// (specifically `NAME` and `HOME` from `bms.player.beatoraja.ir.IRConnection` implementations).
#[derive(Debug, Clone, Default)]
pub struct IrClassMetadata {
    pub class_name: String,
    pub name: Option<String>,
    pub home: Option<String>,
    pub implements_ir: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassFileHeader {
    pub major: u16,
    pub super_class: Option<String>,
}

/// Converts a JVM class file major version (e.g. 52, 61, 65, 69) to its Java feature version (8, 17, 21, 25).
pub fn class_major_to_java_version(major: u16) -> u16 {
    if major >= 45 {
        major - 44
    } else {
        8
    }
}

#[derive(Debug, Clone)]
enum CpEntry {
    Empty,
    Utf8(String),
    StringRef(u16),
    ClassRef(u16),
    Fieldref { class_idx: u16, nat_idx: u16 },
    NameAndType { name_idx: u16, desc_idx: u16 },
    Other,
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }
    fn read_u1(&mut self) -> Option<u8> {
        let v = *self.bytes.get(self.pos)?;
        self.pos += 1;
        Some(v)
    }
    fn read_u2(&mut self) -> Option<u16> {
        let s = self.bytes.get(self.pos..self.pos + 2)?;
        self.pos += 2;
        Some(u16::from_be_bytes([s[0], s[1]]))
    }
    fn read_u4(&mut self) -> Option<u32> {
        let s = self.bytes.get(self.pos..self.pos + 4)?;
        self.pos += 4;
        Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        if self.pos + n > self.bytes.len() {
            return None;
        }
        self.pos += n;
        Some(())
    }
    fn read_bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.bytes.get(self.pos..self.pos + n)?;
        self.pos += n;
        Some(s)
    }
}

fn parse_constant_pool(c: &mut Cursor<'_>) -> Option<(u16, Vec<CpEntry>)> {
    let magic = c.read_u4()?;
    if magic != 0xCAFEBABE {
        return None;
    }
    let _minor = c.read_u2()?;
    let major = c.read_u2()?;
    let cp_count = c.read_u2()? as usize;

    let mut cp = vec![CpEntry::Empty; cp_count];
    let mut idx = 1usize;
    while idx < cp_count {
        let tag = c.read_u1()?;
        match tag {
            1 => {
                // CONSTANT_Utf8
                let len = c.read_u2()? as usize;
                let raw = c.read_bytes(len)?;
                let s = String::from_utf8_lossy(raw).to_string();
                cp[idx] = CpEntry::Utf8(s);
            }
            3 | 4 => {
                // Integer / Float
                c.skip(4)?;
                cp[idx] = CpEntry::Other;
            }
            5 | 6 => {
                // Long / Double (takes 2 slots)
                c.skip(8)?;
                cp[idx] = CpEntry::Other;
                idx += 1;
            }
            7 => {
                // Class
                let name_idx = c.read_u2()?;
                cp[idx] = CpEntry::ClassRef(name_idx);
            }
            8 => {
                // String
                let str_idx = c.read_u2()?;
                cp[idx] = CpEntry::StringRef(str_idx);
            }
            9 => {
                // Fieldref
                let class_idx = c.read_u2()?;
                let nat_idx = c.read_u2()?;
                cp[idx] = CpEntry::Fieldref { class_idx, nat_idx };
            }
            12 => {
                // NameAndType
                let name_idx = c.read_u2()?;
                let desc_idx = c.read_u2()?;
                cp[idx] = CpEntry::NameAndType { name_idx, desc_idx };
            }
            10 | 11 | 17 | 18 => {
                c.skip(4)?;
                cp[idx] = CpEntry::Other;
            }
            15 => {
                c.skip(3)?;
                cp[idx] = CpEntry::Other;
            }
            16 | 19 | 20 => {
                c.skip(2)?;
                cp[idx] = CpEntry::Other;
            }
            _ => return None,
        }
        idx += 1;
    }
    Some((major, cp))
}

/// Reads the class file major version and resolved internal `super_class` name from `.class` bytes.
pub fn read_class_header(bytes: &[u8]) -> Option<ClassFileHeader> {
    let mut c = Cursor::new(bytes);
    let (major, cp) = parse_constant_pool(&mut c)?;
    let _access_flags = c.read_u2()?;
    let _this_class = c.read_u2()?;
    let super_class_idx = c.read_u2()?;
    let super_class = cp_class_name(&cp, super_class_idx).map(|s| s.to_string());
    Some(ClassFileHeader { major, super_class })
}

/// Returns true if the `.class` constant pool contains an exact `CONSTANT_Utf8` entry
/// matching any string in `targets`.
pub fn class_has_utf8_exact(bytes: &[u8], targets: &[&str]) -> bool {
    let mut c = Cursor::new(bytes);
    let Some((_major, cp)) = parse_constant_pool(&mut c) else {
        return false;
    };
    cp.iter().any(|entry| match entry {
        CpEntry::Utf8(s) => targets.contains(&s.as_str()),
        _ => false,
    })
}

/// Returns true if the `.class` constant pool references any of `targets`
/// (either via a `Class` entry or inside a `Utf8` entry such as a field/method descriptor).
pub fn class_references_any(bytes: &[u8], targets: &[&str]) -> bool {
    let mut c = Cursor::new(bytes);
    let Some((_major, cp)) = parse_constant_pool(&mut c) else {
        return false;
    };
    cp.iter().any(|entry| match entry {
        CpEntry::ClassRef(idx) => cp_utf8(&cp, *idx)
            .map(|name| targets.contains(&name))
            .unwrap_or(false),
        CpEntry::Utf8(s) => targets.iter().any(|t| s.contains(t)),
        _ => false,
    })
}

fn cp_utf8(cp: &[CpEntry], i: u16) -> Option<&str> {
    match cp.get(i as usize) {
        Some(CpEntry::Utf8(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn cp_class_name(cp: &[CpEntry], i: u16) -> Option<&str> {
    match cp.get(i as usize) {
        Some(CpEntry::ClassRef(n)) => cp_utf8(cp, *n),
        _ => None,
    }
}

fn cp_string_literal(cp: &[CpEntry], i: u16) -> Option<&str> {
    match cp.get(i as usize) {
        Some(CpEntry::StringRef(u)) => cp_utf8(cp, *u),
        _ => None,
    }
}

pub fn parse_ir_class(bytes: &[u8]) -> Option<IrClassMetadata> {
    let mut c = Cursor::new(bytes);
    let (_major, cp) = parse_constant_pool(&mut c)?;

    let get_utf8 = |i: u16| -> Option<&str> { cp_utf8(&cp, i) };
    let get_class_name = |i: u16| -> Option<&str> { cp_class_name(&cp, i) };
    let get_string_const = |i: u16| -> Option<&str> {
        match cp.get(i as usize) {
            Some(CpEntry::StringRef(u)) => cp_utf8(&cp, *u),
            Some(CpEntry::Utf8(s)) => Some(s.as_str()),
            _ => None,
        }
    };

    let _access_flags = c.read_u2()?;
    let this_class = c.read_u2()?;
    let _super_class = c.read_u2()?;

    let class_name = get_class_name(this_class)
        .unwrap_or("")
        .replace('/', ".");

    let interfaces_count = c.read_u2()? as usize;
    let mut implements_ir = false;
    for _ in 0..interfaces_count {
        let iface = c.read_u2()?;
        if let Some(name) = get_class_name(iface) {
            if name == "bms/player/beatoraja/ir/IRConnection" {
                implements_ir = true;
            }
        }
    }

    let fields_count = c.read_u2()? as usize;
    let mut constants: HashMap<String, String> = HashMap::new();
    for _ in 0..fields_count {
        let _f_flags = c.read_u2()?;
        let name_idx = c.read_u2()?;
        let _desc_idx = c.read_u2()?;
        let attrs_count = c.read_u2()? as usize;
        let field_name = get_utf8(name_idx).unwrap_or("").to_string();

        for _ in 0..attrs_count {
            let attr_name_idx = c.read_u2()?;
            let attr_len = c.read_u4()? as usize;
            let attr_name = get_utf8(attr_name_idx).unwrap_or("");
            if attr_name == "ConstantValue" && attr_len == 2 {
                let const_idx = c.read_u2()?;
                if let Some(val) = get_string_const(const_idx) {
                    constants.insert(field_name.clone(), val.to_string());
                }
            } else {
                c.skip(attr_len)?;
            }
        }
    }

    // Fallback: if NAME or HOME was initialized in static{} instead of ConstantValue,
    // scan Utf8 entries for obvious http(s):// URL if HOME wasn't a ConstantValue.
    let home = constants.get("HOME").cloned().or_else(|| {
        if implements_ir {
            cp.iter().find_map(|entry| {
                if let CpEntry::Utf8(s) = entry {
                    if (s.starts_with("https://") || s.starts_with("http://"))
                        && !s.contains("schema")
                        && !s.contains("w3.org")
                        && s.len() < 120
                    {
                        return Some(s.clone());
                    }
                }
                None
            })
        } else {
            None
        }
    });

    Some(IrClassMetadata {
        class_name,
        name: constants.get("NAME").cloned(),
        home,
        implements_ir,
    })
}

const HTTP_DOWNLOAD_SOURCE_META_CLASS: &str = "bms/tool/mdprocessor/HttpDownloadSourceMeta";
const HTTP_DOWNLOAD_SOURCE_META_DESC: &str = "Lbms/tool/mdprocessor/HttpDownloadSourceMeta;";

/// Extracts the internal class names (e.g. `bms/tool/mdprocessor/KonmaiDownloadSource`)
/// whose `META: HttpDownloadSourceMeta` static field is referenced by `HttpDownloadProcessor.class`.
pub fn parse_http_download_source_classes(bytes: &[u8]) -> Option<Vec<String>> {
    let mut c = Cursor::new(bytes);
    let (_major, cp) = parse_constant_pool(&mut c)?;

    let mut classes = Vec::new();
    for entry in &cp {
        if let CpEntry::Fieldref { class_idx, nat_idx } = entry {
            let Some(cls) = cp_class_name(&cp, *class_idx) else {
                continue;
            };
            let Some(CpEntry::NameAndType { name_idx, desc_idx }) = cp.get(*nat_idx as usize)
            else {
                continue;
            };
            if cp_utf8(&cp, *name_idx) == Some("META")
                && cp_utf8(&cp, *desc_idx) == Some(HTTP_DOWNLOAD_SOURCE_META_DESC)
                && cls.starts_with("bms/tool/mdprocessor/")
                && !classes.iter().any(|existing| existing == cls)
            {
                classes.push(cls.to_string());
            }
        }
    }

    Some(classes)
}

/// Extracts the `META.getName()` string literal from an Endless Dream `*DownloadSource.class`
/// static initializer (`new HttpDownloadSourceMeta("<name>", ...)`).
pub fn parse_download_source_meta_name(bytes: &[u8]) -> Option<String> {
    let mut c = Cursor::new(bytes);
    let (_major, cp) = parse_constant_pool(&mut c)?;

    let _access_flags = c.read_u2()?;
    let _this_class = c.read_u2()?;
    let _super_class = c.read_u2()?;

    let interfaces_count = c.read_u2()? as usize;
    c.skip(interfaces_count.checked_mul(2)?)?;

    let fields_count = c.read_u2()? as usize;
    for _ in 0..fields_count {
        c.skip(6)?; // access_flags, name_index, descriptor_index
        let attrs_count = c.read_u2()? as usize;
        for _ in 0..attrs_count {
            let _attr_name = c.read_u2()?;
            let attr_len = c.read_u4()? as usize;
            c.skip(attr_len)?;
        }
    }

    let methods_count = c.read_u2()? as usize;
    for _ in 0..methods_count {
        let _m_flags = c.read_u2()?;
        let name_idx = c.read_u2()?;
        let desc_idx = c.read_u2()?;
        let attrs_count = c.read_u2()? as usize;
        let is_clinit =
            cp_utf8(&cp, name_idx) == Some("<clinit>") && cp_utf8(&cp, desc_idx) == Some("()V");

        for _ in 0..attrs_count {
            let attr_name_idx = c.read_u2()?;
            let attr_len = c.read_u4()? as usize;
            let attr_bytes = c.read_bytes(attr_len)?;
            if !is_clinit || cp_utf8(&cp, attr_name_idx) != Some("Code") {
                continue;
            }
            let mut ac = Cursor::new(attr_bytes);
            let _max_stack = ac.read_u2()?;
            let _max_locals = ac.read_u2()?;
            let code_len = ac.read_u4()? as usize;
            let code = ac.read_bytes(code_len)?;

            // Match javac's pattern:
            //   new HttpDownloadSourceMeta (0xBB u2)
            //   dup                        (0x59)
            //   ldc/ldc_w "<name>"         (0x12 u1 | 0x13 u2)
            for i in 0..code.len() {
                if code[i] != 0xBB || i + 5 >= code.len() {
                    continue;
                }
                let class_idx = u16::from_be_bytes([code[i + 1], code[i + 2]]);
                if cp_class_name(&cp, class_idx) != Some(HTTP_DOWNLOAD_SOURCE_META_CLASS) {
                    continue;
                }
                if code[i + 3] != 0x59 {
                    continue;
                }
                let str_idx = match code[i + 4] {
                    0x12 => code[i + 5] as u16,
                    0x13 if i + 6 < code.len() => u16::from_be_bytes([code[i + 5], code[i + 6]]),
                    _ => continue,
                };
                if let Some(name) = cp_string_literal(&cp, str_idx) {
                    if !name.is_empty() {
                        return Some(name.to_string());
                    }
                }
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_header_class(major: u16, this_cls: &str, super_cls: Option<&str>, extra_ref: Option<&str>) -> Vec<u8> {
        let mut cp_bytes = Vec::new();
        let mut idx = 1u16;
        let push_utf8 = |buf: &mut Vec<u8>, s: &str, i: &mut u16| -> u16 {
            buf.push(1);
            buf.extend_from_slice(&(s.len() as u16).to_be_bytes());
            buf.extend_from_slice(s.as_bytes());
            let cur = *i;
            *i += 1;
            cur
        };
        let push_cls = |buf: &mut Vec<u8>, u: u16, i: &mut u16| -> u16 {
            buf.push(7);
            buf.extend_from_slice(&u.to_be_bytes());
            let cur = *i;
            *i += 1;
            cur
        };

        let u_this = push_utf8(&mut cp_bytes, this_cls, &mut idx);
        let c_this = push_cls(&mut cp_bytes, u_this, &mut idx);
        let c_super = if let Some(s) = super_cls {
            let u_super = push_utf8(&mut cp_bytes, s, &mut idx);
            push_cls(&mut cp_bytes, u_super, &mut idx)
        } else {
            0
        };
        if let Some(ext) = extra_ref {
            let u_ext = push_utf8(&mut cp_bytes, ext, &mut idx);
            let _ = push_cls(&mut cp_bytes, u_ext, &mut idx);
        }

        let mut out = Vec::new();
        out.extend_from_slice(&0xCAFEBABEu32.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&major.to_be_bytes());
        out.extend_from_slice(&idx.to_be_bytes());
        out.extend_from_slice(&cp_bytes);
        out.extend_from_slice(&0x0021u16.to_be_bytes()); // access_flags
        out.extend_from_slice(&c_this.to_be_bytes());
        out.extend_from_slice(&c_super.to_be_bytes());
        out
    }

    #[test]
    fn reads_class_header_and_maps_java_versions() {
        assert_eq!(class_major_to_java_version(52), 8);
        assert_eq!(class_major_to_java_version(61), 17);
        assert_eq!(class_major_to_java_version(65), 21);
        assert_eq!(class_major_to_java_version(69), 25);
        assert_eq!(class_major_to_java_version(44), 8);

        assert_eq!(read_class_header(b"stub"), None);

        let fx_cls = build_header_class(
            61,
            "bms/player/beatoraja/MainLoader",
            Some("javafx/application/Application"),
            None,
        );
        assert_eq!(
            read_class_header(&fx_cls),
            Some(ClassFileHeader {
                major: 61,
                super_class: Some("javafx/application/Application".to_string()),
            })
        );

        let obj_cls = build_header_class(
            65,
            "bms/player/beatoraja/DesktopLauncher",
            Some("java/lang/Object"),
            None,
        );
        assert_eq!(
            read_class_header(&obj_cls),
            Some(ClassFileHeader {
                major: 65,
                super_class: Some("java/lang/Object".to_string()),
            })
        );

        let web_cls = build_header_class(
            61,
            "bms/player/beatoraja/launcher/PlayConfigurationView$1",
            Some("java/lang/Object"),
            Some("javafx/scene/web/WebView"),
        );
        assert!(class_references_any(
            &web_cls,
            &["javafx/scene/web/WebView", "javafx/scene/web/WebEngine"]
        ));
        assert!(!class_references_any(
            &fx_cls,
            &["javafx/scene/web/WebView", "javafx/scene/web/WebEngine"]
        ));
    }

    #[test]
    fn class_has_utf8_exact_matches_only_whole_entries() {
        assert!(!class_has_utf8_exact(b"not-a-class", &["anything"]));

        let cls = build_header_class(
            61,
            "bms/player/beatoraja/PlayerConfig",
            Some("java/lang/Object"),
            Some("beatoraja.wasapiMode"),
        );

        assert!(class_has_utf8_exact(&cls, &["beatoraja.wasapiMode"]));
        assert!(class_has_utf8_exact(
            &cls,
            &["other", "bms/player/beatoraja/PlayerConfig"]
        ));
        assert!(!class_has_utf8_exact(&cls, &["wasapiMode"]));
        assert!(!class_has_utf8_exact(&cls, &["beatoraja.wasapi"]));
        assert!(!class_has_utf8_exact(&cls, &["PlayerConfig"]));
    }
}
