//! 纯解析层：zip 中央目录、二进制 `AndroidManifest.xml`、`resources.arsc`。
//!
//! 不碰设备、不做 I/O，只认字节。格式不认识就返回 `None`，绝不 panic。
//! 需要的数据源只有“按区间读字节”一个能力（[`ByteSource`]），所以既能接手机上的 APK，
//! 也能在测试里接一段内存。
//!
//! ## 格式速记
//!
//! - 所有整数都是小端。
//! - 资源块头：`type: u16, headerSize: u16, size: u32`。
//! - 字符串池（`0x0001`）：`stringCount, styleCount, flags, stringsStart, stylesStart` 五个 `u32`，
//!   之后是偏移表，再之后是字符串本体。`flags` 的第 8 位为 1 表示 UTF-8，否则是 UTF-16LE。
//! - 二进制 XML（`0x0003`）：开始元素 `0x0102`、结束元素 `0x0103`。
//! - 资源表（`0x0002`）：全局字符串池 + 若干包块 `0x0200`；包块里是类型块 `0x0201`。
//! - 资源 ID `0xPPTTEEEE`：包 `PP`、类型 `TT`、条目 `EEEE`。
//!
//! 参考：<https://developer.android.com/reference/android/R.styleable> 与 AOSP
//! `frameworks/base/libs/androidfw/include/androidfw/ResourceTypes.h`。

use flate2::read::DeflateDecoder;
use std::io::Read;

/// 解压后的单个条目上限，防止畸形数据把内存撑爆
const MAX_INFLATED: u64 = 512 << 20;
/// 字符串索引“无”的哨兵值
const NONE: u32 = 0xFFFF_FFFF;

// ================================================================ 数据源与结果

/// 按区间读字节的数据源：手机上的 APK 或内存里的一段
pub trait ByteSource {
    /// 文件总长度
    fn len(&self) -> u64;
    /// 是否为空
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// 读取 `[start, start + len)`。到文件末尾可以读短（调用方会按实际长度判断），
    /// 只有起始位置越界或读取失败才是错误
    fn read(&mut self, start: u64, len: u64) -> Result<Vec<u8>, String> {
        self.read_many(&[(start, len)])
            .map(|mut parts| parts.pop().unwrap_or_default())
    }
    /// 一次读取多个区间。默认实现是逐个 [`read`](Self::read)，设备实现会合并成一次调用
    fn read_many(&mut self, ranges: &[(u64, u64)]) -> Result<Vec<Vec<u8>>, String> {
        ranges
            .iter()
            .map(|&(start, len)| self.read(start, len))
            .collect()
    }
}

/// 从 APK 里读出来的信息
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApkMeta {
    /// 桌面上显示的应用名
    pub label: Option<String>,
    /// PNG 格式的图标字节
    pub icon_png: Option<Vec<u8>>,
}

// ================================================================ 小端读取

fn u16_at(buf: &[u8], at: usize) -> Option<u16> {
    buf.get(at..at + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(buf: &[u8], at: usize) -> Option<u32> {
    buf.get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn u64_at(buf: &[u8], at: usize) -> Option<u64> {
    buf.get(at..at + 8)
        .map(|b| u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
}

// ================================================================ zip

const EOCD_SIG: u32 = 0x0605_4b50;
const ZIP64_EOCD_SIG: u32 = 0x0606_4b50;
const ZIP64_LOCATOR_SIG: u32 = 0x0706_4b50;
const CD_SIG: u32 = 0x0201_4b50;
const LFH_SIG: u32 = 0x0403_4b50;
const NO_ENTRY32: u32 = 0xFFFF_FFFF;

/// zip 中央目录里的一条
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipEntry {
    pub name: String,
    /// 0 = 原样存储，8 = deflate
    pub method: u16,
    /// 压缩后长度
    pub csize: u64,
    /// 解压后长度
    pub usize_: u64,
    pub crc: u32,
    /// 本地文件头在文件里的偏移
    pub lho: u64,
}

/// 从文件尾部找出中央目录：`(偏移, 长度, ZIP64 结束记录的偏移)`。
/// 末尾那个 `Some` 表示偏移和长度还是哨兵值，需要再去读 ZIP64 结束记录。
#[must_use]
pub fn parse_eocd(tail: &[u8]) -> Option<(u64, u64, Option<u64>)> {
    if tail.len() < 22 {
        return None;
    }
    let mut i = tail.len() - 22;
    loop {
        if u32_at(tail, i) == Some(EOCD_SIG)
            && usize::from(u16_at(tail, i + 20)?) + 22 <= tail.len() - i
        {
            let size = u64::from(u32_at(tail, i + 12)?);
            let offset = u64::from(u32_at(tail, i + 16)?);
            if size != u64::from(NO_ENTRY32) && offset != u64::from(NO_ENTRY32) {
                return Some((offset, size, None));
            }
            // ZIP64：定位器紧挨在前面，里面记着结束记录的位置
            let locator = i.checked_sub(20)?;
            let record = if u32_at(tail, locator) == Some(ZIP64_LOCATOR_SIG) {
                u64_at(tail, locator + 8)
            } else {
                None
            };
            return Some((offset, size, record));
        }
        if i == 0 {
            return None;
        }
        i -= 1;
    }
}

/// 解析 ZIP64 结束记录：`(中央目录偏移, 长度)`
#[must_use]
pub fn parse_zip64_eocd(record: &[u8]) -> Option<(u64, u64)> {
    if u32_at(record, 0)? != ZIP64_EOCD_SIG {
        return None;
    }
    Some((u64_at(record, 48)?, u64_at(record, 40)?))
}

/// 条目的名字长度、扩展长度、注释长度是否合理，且紧接着的是下一条目录记录
fn cd_entry_is_sane(cd: &[u8], at: usize) -> bool {
    let (Some(name), Some(extra), Some(comment)) = (
        u16_at(cd, at + 28),
        u16_at(cd, at + 30),
        u16_at(cd, at + 32),
    ) else {
        return false;
    };
    let name = usize::from(name);
    if name == 0 || name > 1024 {
        return false;
    }
    let Some(next) = at.checked_add(46 + name + usize::from(extra) + usize::from(comment)) else {
        return false;
    };
    next <= cd.len() && matches!(u32_at(cd, next), None | Some(CD_SIG | EOCD_SIG))
}

/// 找到缓冲区里第一条目录记录的位置。
/// APK 签名块插在文件数据和中央目录之间，个别打包工具不更新结束记录里的偏移，
/// 所以来读的位置可能比真正的目录开头早，需要往后扫。
fn find_cd_start(cd: &[u8]) -> usize {
    let limit = cd.len().saturating_sub(46);
    (0..=limit)
        .find(|&i| u32_at(cd, i) == Some(CD_SIG) && cd_entry_is_sane(cd, i))
        .unwrap_or(0)
}

/// 解析 ZIP64 扩展字段里被截断成哨兵值的三个数：`(压缩长度, 原始长度, 本地头偏移)`
fn zip64_fields(extra: Option<&[u8]>, csize: u32, usize_: u32, lho: u32) -> (u64, u64, u64) {
    let mut out = (u64::from(csize), u64::from(usize_), u64::from(lho));
    let Some(extra) = extra else {
        return out;
    };
    let mut pos = 0;
    while pos + 4 <= extra.len()
        && let (Some(id), Some(size)) = (u16_at(extra, pos), u16_at(extra, pos + 2))
    {
        let body = extra.get(pos + 4..pos + 4 + usize::from(size));
        if id == 0x0001
            && let Some(body) = body
        {
            // 三个字段按固定顺序出现，只有原值是哨兵值的才存在
            let mut at = 0;
            for slot in [&mut out.0, &mut out.1, &mut out.2] {
                if *slot == u64::from(NO_ENTRY32) {
                    let Some(value) = u64_at(body, at) else {
                        break;
                    };
                    *slot = value;
                    at += 8;
                }
            }
            break;
        }
        pos += 4 + usize::from(size);
    }
    out
}

/// 解析中央目录缓冲区里的全部条目
#[must_use]
pub fn parse_central_directory(cd: &[u8]) -> Vec<ZipEntry> {
    let mut entries = Vec::new();
    let mut pos = find_cd_start(cd);
    while pos + 46 <= cd.len() && u32_at(cd, pos) == Some(CD_SIG) {
        let (Some(name_len), Some(extra_len), Some(comment_len)) = (
            u16_at(cd, pos + 28),
            u16_at(cd, pos + 30),
            u16_at(cd, pos + 32),
        ) else {
            break;
        };
        let (name_len, extra_len, comment_len) = (
            usize::from(name_len),
            usize::from(extra_len),
            usize::from(comment_len),
        );
        let name_at = pos + 46;
        let name = cd
            .get(name_at..name_at + name_len)
            .map_or_else(String::new, |b| String::from_utf8_lossy(b).into_owned());
        let extra = cd.get(name_at + name_len..name_at + name_len + extra_len);
        let (csize, usize_, lho) = zip64_fields(
            extra,
            u32_at(cd, pos + 20).unwrap_or(0),
            u32_at(cd, pos + 24).unwrap_or(0),
            u32_at(cd, pos + 42).unwrap_or(0),
        );
        entries.push(ZipEntry {
            name,
            method: u16_at(cd, pos + 10).unwrap_or(0),
            csize,
            usize_,
            crc: u32_at(cd, pos + 16).unwrap_or(0),
            lho,
        });
        pos = name_at + name_len + extra_len + comment_len;
    }
    entries
}

/// 解压一个条目的内容。`buf` 从该条目的本地文件头开始
#[must_use]
pub fn extract(buf: &[u8], entry: &ZipEntry) -> Option<Vec<u8>> {
    if u32_at(buf, 0)? != LFH_SIG {
        return None;
    }
    let start = 30 + usize::from(u16_at(buf, 26)?) + usize::from(u16_at(buf, 28)?);
    let end = start.checked_add(usize::try_from(entry.csize).ok()?)?;
    inflate(buf.get(start..end)?, entry.method)
}

fn inflate(raw: &[u8], method: u16) -> Option<Vec<u8>> {
    match method {
        0 => Some(raw.to_vec()),
        8 => {
            let mut out = Vec::new();
            DeflateDecoder::new(raw)
                .take(MAX_INFLATED)
                .read_to_end(&mut out)
                .ok()?;
            Some(out)
        }
        _ => None,
    }
}

// ================================================================ 字符串池

fn len8(buf: &[u8], at: usize) -> Option<(usize, usize)> {
    let first = usize::from(*buf.get(at)?);
    if first & 0x80 != 0 {
        let second = usize::from(*buf.get(at + 1)?);
        Some((((first & 0x7F) << 8) | second, at + 2))
    } else {
        Some((first, at + 1))
    }
}

fn len16(buf: &[u8], at: usize) -> Option<(usize, usize)> {
    let first = usize::from(u16_at(buf, at)?);
    if first & 0x8000 != 0 {
        let second = usize::from(u16_at(buf, at + 2)?);
        Some((((first & 0x7FFF) << 16) | second, at + 4))
    } else {
        Some((first, at + 2))
    }
}

fn decode_string(buf: &[u8], at: usize, utf8: bool) -> Option<String> {
    if utf8 {
        // UTF-8 字符串先记字符数，再记字节长度
        let (_chars, at) = len8(buf, at)?;
        let (bytes, at) = len8(buf, at)?;
        if bytes == 0 {
            return Some(String::new());
        }
        let slice = buf.get(at..at + bytes)?;
        Some(String::from_utf8_lossy(slice).into_owned())
    } else {
        let (units, at) = len16(buf, at)?;
        if units == 0 {
            return Some(String::new());
        }
        let slice = buf.get(at..at + units * 2)?;
        let code_units: Vec<u16> = slice
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        String::from_utf16(&code_units).ok()
    }
}

type StringPool = Vec<Option<String>>;

fn pool_get(pool: &[Option<String>], index: u32) -> Option<String> {
    pool.get(index as usize).cloned().flatten()
}

/// 解析一个字符串池块（`buf` 从块头开始）。坏掉的条目记为 `None`，不影响其余条目
#[must_use]
pub fn parse_string_pool(buf: &[u8]) -> Option<StringPool> {
    if buf.len() < 28 || u16_at(buf, 0)? != 0x0001 {
        return None;
    }
    let header_size = usize::from(u16_at(buf, 2)?);
    let size = (u32_at(buf, 4)? as usize).min(buf.len());
    let count = u32_at(buf, 8)? as usize;
    let flags = u32_at(buf, 16)?;
    let strings_start = u32_at(buf, 20)? as usize;
    let utf8 = flags & (1 << 8) != 0;
    let mut pool = Vec::with_capacity(count.min(1 << 16));
    for i in 0..count {
        // 单条字符串坏了记为 None，不影响其它条目
        pool.push(
            u32_at(buf, header_size + i * 4).and_then(|offset| {
                decode_string(&buf[..size], strings_start + offset as usize, utf8)
            }),
        );
    }
    Some(pool)
}

// ================================================================ 二进制 XML

/// 清单里的一个属性值：字面量或资源引用（`@string/app_name` 这种）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Literal(String),
    Resource(u32),
}

/// XML 节点（只保留名字、属性和子节点）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct XmlNode {
    pub name: String,
    /// `(属性名, 命名空间, 值)`
    pub attrs: Vec<(String, Option<String>, Value)>,
    pub children: Vec<XmlNode>,
}

impl XmlNode {
    /// 取某个属性的值。同名属性优先取 android 命名空间下的，其次是没写命名空间的
    #[must_use]
    pub fn attr(&self, name: &str) -> Option<&Value> {
        self.attrs
            .iter()
            .find(|(n, ns, _)| n == name && matches!(ns.as_deref(), None | Some(ANDROID_NS)))
            .or_else(|| self.attrs.iter().find(|(n, _, _)| n == name))
            .map(|(_, _, value)| value)
    }

    /// 直接子节点里名字匹配的那些
    fn children_named<'a>(
        &'a self,
        names: &'a [&'a str],
    ) -> impl Iterator<Item = &'a XmlNode> + 'a {
        self.children
            .iter()
            .filter(move |node| names.contains(&node.name.as_str()))
    }

    /// 第一个名字匹配的直接子节点
    fn first_child<'a>(&'a self, name: &'a str) -> Option<&'a XmlNode> {
        self.children.iter().find(|node| node.name == name)
    }
}

const ANDROID_NS: &str = "http://schemas.android.com/apk/res/android";
const MAIN_ACTION: &str = "android.intent.action.MAIN";
const LAUNCHER_CATEGORY: &str = "android.intent.category.LAUNCHER";
const ROOT: &str = "__root__";

/// 把 `AndroidManifest.xml` 的二进制内容解析成节点树，返回 `manifest` 节点
#[must_use]
pub fn parse_binary_xml(data: &[u8]) -> Option<XmlNode> {
    if u16_at(data, 0)? != 0x0003 {
        return None;
    }
    let end = (u32_at(data, 4)? as usize).min(data.len());
    let mut pool: StringPool = Vec::new();
    let mut stack: Vec<XmlNode> = vec![XmlNode {
        name: ROOT.into(),
        ..XmlNode::default()
    }];
    let mut pos = usize::from(u16_at(data, 2)?);

    while pos + 8 <= end {
        let (Some(kind), Some(header_size), Some(size)) = (
            u16_at(data, pos),
            u16_at(data, pos + 2),
            u32_at(data, pos + 4),
        ) else {
            break;
        };
        let (header_size, size) = (usize::from(header_size), size as usize);
        if size < 8 || pos + size > end {
            break;
        }
        match kind {
            0x0001 if pool.is_empty() => {
                if let Some(parsed) = parse_string_pool(&data[pos..pos + size]) {
                    pool = parsed;
                }
            }
            0x0102 => {
                if let Some(node) = parse_start_element(data, pos, header_size, &pool) {
                    stack.push(node);
                }
            }
            0x0103 if stack.len() > 1 => {
                let node = stack.pop().unwrap_or_default();
                stack.last_mut()?.children.push(node);
            }
            _ => {}
        }
        pos += size;
    }
    while stack.len() > 1 {
        let node = stack.pop().unwrap_or_default();
        stack.last_mut()?.children.push(node);
    }
    let root = stack.pop()?;
    root.first_child("manifest").cloned()
}

fn parse_start_element(
    data: &[u8],
    pos: usize,
    header_size: usize,
    pool: &StringPool,
) -> Option<XmlNode> {
    // 节点头固定 16 字节：块头 8 + 行号 4 + 注释 4；之后是 ns(4) name(4) 和属性表
    let node = pos + header_size;
    let _ns = u32_at(data, node)?;
    let name = pool_get(pool, u32_at(data, node + 4)?)?;
    let attr_start = usize::from(u16_at(data, node + 8)?);
    let attr_size = usize::from(u16_at(data, node + 10)?);
    let attr_count = usize::from(u16_at(data, node + 12)?);
    let mut attrs = Vec::with_capacity(attr_count);
    for i in 0..attr_count {
        // 每个属性 20 字节：ns(4) name(4) rawValue(4) {size(2) res0(1) dataType(1) data(4)}
        let at = node + attr_start + i * attr_size.max(20);
        let attr_ns = u32_at(data, at)?;
        let attr_name = u32_at(data, at + 4)?;
        let raw = u32_at(data, at + 8)?;
        let data_type = *data.get(at + 15)?;
        let data_value = u32_at(data, at + 16)?;
        let value = match (raw, data_type) {
            (raw, _) if raw != NONE => Value::Literal(pool_get(pool, raw)?),
            (_, 0x03) => Value::Literal(pool_get(pool, data_value)?),
            (_, 0x01) => Value::Resource(data_value),
            _ => Value::Literal(data_value.to_string()),
        };
        attrs.push((
            pool_get(pool, attr_name)?,
            if attr_ns == NONE {
                None
            } else {
                pool_get(pool, attr_ns)
            },
            value,
        ));
    }
    Some(XmlNode {
        name,
        attrs,
        children: Vec::new(),
    })
}

/// 从清单树里提取我们关心的几个属性
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ManifestInfo {
    pub package: Option<String>,
    pub app_label: Option<Value>,
    pub app_icon: Option<Value>,
    /// 桌面图标对应的那个界面（启动入口）自己的名称与图标，优先级高于 application 的
    pub launcher_label: Option<Value>,
    pub launcher_icon: Option<Value>,
}

/// 找到带 LAUNCHER 分类、且没有 `enabled=false` 的 activity / activity-alias
fn is_launcher(node: &XmlNode) -> bool {
    if matches!(node.attr("enabled"), Some(Value::Literal(flag)) if flag == "false" || flag == "0")
    {
        return false;
    }
    node.children_named(&["intent-filter"]).any(|filter| {
        filter
            .children_named(&["action"])
            .any(|action| matches!(action.attr("name"), Some(Value::Literal(name)) if name == MAIN_ACTION))
            && filter
                .children_named(&["category"])
                .any(|category| matches!(category.attr("name"), Some(Value::Literal(name)) if name == LAUNCHER_CATEGORY))
    })
}

#[must_use]
pub fn read_manifest(manifest: &XmlNode) -> ManifestInfo {
    let package = match manifest.attr("package") {
        Some(Value::Literal(text)) => Some(text.clone()),
        _ => None,
    };
    let Some(app) = manifest.first_child("application") else {
        return ManifestInfo {
            package,
            ..ManifestInfo::default()
        };
    };
    let launcher = app
        .children_named(&["activity", "activity-alias"])
        .find(|node| is_launcher(node));
    ManifestInfo {
        package,
        app_label: app.attr("label").cloned(),
        app_icon: app.attr("icon").cloned(),
        launcher_label: launcher.and_then(|node| node.attr("label").cloned()),
        launcher_icon: launcher.and_then(|node| node.attr("icon").cloned()),
    }
}

// ================================================================ 资源表

const TYPE_STR: u8 = 0x03;

/// 资源表里的一个取值：`data` 在 `TYPE_STR` 时是全局字符串池的下标
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ResValue {
    data_type: u8,
    data: u32,
}

/// 一个类型块里条目偏移表的三种形态
enum Offsets {
    U32(Vec<u32>),
    U16(Vec<u16>),
    Sparse(Vec<(u16, u16)>),
}

impl Offsets {
    fn get(&self, entry: usize) -> Option<u32> {
        match self {
            Self::U32(list) => list.get(entry).copied().filter(|v| *v != NO_ENTRY32),
            Self::U16(list) => list
                .get(entry)
                .copied()
                .filter(|v| *v != 0xFFFF)
                .map(u32::from),
            Self::Sparse(list) => list
                .iter()
                .find(|(idx, _)| usize::from(*idx) == entry)
                .map(|(_, offset)| u32::from(*offset) * 4),
        }
    }
}

struct ResType {
    id: u8,
    /// 类型块在整块数据里的位置；`entries_start` 相对于它
    chunk_at: usize,
    entries_start: u32,
    /// 偏移表在整块数据里的位置
    offsets_at: usize,
    offset_count: u32,
    /// 这个类型块的配置（`ResTable_config`）在整块数据里的位置
    config_at: usize,
    sparse: bool,
    offset16: bool,
}

struct ResPackage {
    id: u8,
    type_id_offset: u32,
    types: Vec<ResType>,
}

/// 解析后的 `resources.arsc`
pub struct ResourceTable<'a> {
    data: &'a [u8],
    global: StringPool,
    packages: Vec<ResPackage>,
}

impl<'a> ResourceTable<'a> {
    /// 解析 `resources.arsc` 的全部内容
    #[must_use]
    pub fn parse(data: &'a [u8]) -> Option<Self> {
        if u16_at(data, 0)? != 0x0002 {
            return None;
        }
        let end = (u32_at(data, 4)? as usize).min(data.len());
        let mut pos = usize::from(u16_at(data, 2)?);
        let mut table = Self {
            data,
            global: Vec::new(),
            packages: Vec::new(),
        };
        while pos + 8 <= end {
            let kind = u16_at(data, pos)?;
            let header_size = usize::from(u16_at(data, pos + 2)?);
            let size = u32_at(data, pos + 4)? as usize;
            if size < 8 || pos + size > end {
                break;
            }
            match kind {
                0x0001 if table.global.is_empty() => {
                    table.global = parse_string_pool(&data[pos..pos + size])?;
                }
                0x0200 => {
                    if let Some(package) = parse_package(&data[pos..pos + size], pos, header_size) {
                        table.packages.push(package);
                    }
                }
                _ => {}
            }
            pos += size;
        }
        Some(table)
    }

    /// 某个资源的全部取值，附带每个取值所在配置的位置（用来判断语言）
    fn values(&self, id: u32) -> Vec<(usize, ResValue)> {
        let package_id = u8::try_from(id >> 24).unwrap_or(0);
        let type_id = (id >> 16) & 0xFF;
        let entry = usize::try_from(id & 0xFFFF).unwrap_or(usize::MAX);
        let mut found = Vec::new();
        for package in &self.packages {
            if package.id != package_id {
                continue;
            }
            for ty in &package.types {
                if u32::from(ty.id) != type_id + package.type_id_offset {
                    continue;
                }
                let Some(offset) = ty.offsets(self.data).get(entry) else {
                    continue;
                };
                // entriesStart 和偏移表里的值都相对于类型块的开头
                let Some(at) = ty
                    .chunk_at
                    .checked_add(ty.entries_start as usize)
                    .and_then(|at| at.checked_add(offset as usize))
                else {
                    continue;
                };
                // ResTable_entry：size(2) flags(2) key(4)；flags 第 0 位为 1 表示是“复杂”条目
                let (Some(size), Some(flags)) = (u16_at(self.data, at), u16_at(self.data, at + 2))
                else {
                    continue;
                };
                let value = if flags & 1 == 0 {
                    // 紧跟在条目头后面的 Res_value：size(2) res0(1) dataType(1) data(4)
                    self.res_value(at + usize::from(size))
                } else {
                    // 复杂条目：parent(4) count(4) 之后是若干 {name(4) Res_value(8)}，取第一个字符串值
                    let count = u32_at(self.data, at + 12).unwrap_or(0);
                    (0..count.min(64)).find_map(|i| {
                        let map = at + usize::from(size) + usize::try_from(i).unwrap_or(0) * 12;
                        self.res_value(map + 4)
                    })
                };
                if let Some(value) = value {
                    found.push((ty.config_at, value));
                }
            }
        }
        found
    }

    /// 读取 `at` 处的 `Res_value`
    fn res_value(&self, at: usize) -> Option<ResValue> {
        Some(ResValue {
            data_type: *self.data.get(at + 3)?,
            data: u32_at(self.data, at + 4)?,
        })
    }

    /// 资源对应的字符串，按 简体中文 > 中文 > 默认 > 其它 的顺序挑
    #[must_use]
    pub fn string(&self, id: u32) -> Option<String> {
        self.values(id)
            .into_iter()
            .filter(|(_, value)| value.data_type == TYPE_STR)
            .map(|(config_at, value)| (locale_rank(self.data, config_at), value.data))
            .max_by_key(|(rank, _)| *rank)
            .and_then(|(_, index)| pool_get(&self.global, index))
    }

    /// 图标资源在 APK 里的文件路径。自适应图标的 XML 读不了，只挑位图，优先高分辨率
    #[must_use]
    pub fn icon_path(&self, id: u32) -> Option<String> {
        self.values(id)
            .into_iter()
            .filter(|(_, value)| value.data_type == TYPE_STR)
            .filter_map(|(config_at, value)| {
                let path = pool_get(&self.global, value.data)?;
                let bitmap = [".png", ".webp", ".jpg"]
                    .iter()
                    .any(|ext| path.to_lowercase().ends_with(ext));
                Some((bitmap, u16_at(self.data, config_at + 14).unwrap_or(0), path))
            })
            .max_by_key(|(bitmap, density, _)| (*bitmap, *density))
            .map(|(_, _, path)| path)
    }
}

fn parse_package(buf: &[u8], abs: usize, header_size: usize) -> Option<ResPackage> {
    let end = (u32_at(buf, 4)? as usize).min(buf.len());
    // 包头：id(4) name(256) typeStrings(4) lastPublicType(4) keyStrings(4) lastPublicKey(4) [typeIdOffset(4)]
    #[allow(
        clippy::cast_possible_truncation,
        reason = "包 id 的低 8 位就是 typeId 的来源，高位按规范丢弃"
    )]
    let id = u32_at(buf, 8)? as u8;
    let type_id_offset = if header_size >= 288 {
        u32_at(buf, 284)?
    } else {
        0
    };
    let mut pos = header_size.max(8);
    let mut types = Vec::new();
    while pos + 8 <= end {
        let kind = u16_at(buf, pos)?;
        let chunk_header = usize::from(u16_at(buf, pos + 2)?);
        let size = u32_at(buf, pos + 4)? as usize;
        if size < 8 || pos + size > end {
            break;
        }
        if kind == 0x0201 {
            // 类型块：id(1) flags(1) reserved(2) entryCount(4) entriesStart(4) config(…)
            let entry_count = u32_at(buf, pos + 12)?;
            let flags = *buf.get(pos + 9)?;
            types.push(ResType {
                id: *buf.get(pos + 8)?,
                chunk_at: abs + pos,
                entries_start: u32_at(buf, pos + 16)?,
                offsets_at: abs + pos + chunk_header,
                offset_count: entry_count,
                config_at: abs + pos + 20,
                sparse: flags & 0x01 != 0,
                offset16: flags & 0x02 != 0,
            });
        }
        pos += size;
    }
    Some(ResPackage {
        id,
        type_id_offset,
        types,
    })
}

impl ResType {
    fn offsets(&self, data: &[u8]) -> Offsets {
        let count = self.offset_count as usize;
        let at = self.offsets_at;
        let u16s = |step| {
            (0..count)
                .filter_map(|i| u16_at(data, at + i * step))
                .collect::<Vec<u16>>()
        };
        if self.sparse {
            Offsets::Sparse(u16s(4).chunks(2).map(|pair| (pair[0], pair[1])).collect())
        } else if self.offset16 {
            Offsets::U16(u16s(2))
        } else {
            Offsets::U32(
                (0..count)
                    .filter_map(|i| u32_at(data, at + i * 4))
                    .collect(),
            )
        }
    }
}

/// `ResTable_config` 的前 12 字节：size(4) mcc(2) mnc(2) language(2) country(2)
fn locale_rank(data: &[u8], config_at: usize) -> u8 {
    let language = data.get(config_at + 8..config_at + 10);
    let country = data.get(config_at + 10..config_at + 12);
    match (language, country) {
        (Some(b"zh"), Some(b"CN")) => 3,
        (Some(b"zh"), _) => 2,
        (Some(&[0, 0]), Some(&[0, 0])) => 1,
        _ => 0,
    }
}

// ================================================================ 整体流程

const TAIL_BYTES: u64 = 66_000;
const CD_SLACK: u64 = 1 << 20;
const LFH_SLACK: u64 = 1 << 16;
const MAX_MANIFEST_BYTES: u64 = 8 << 20;
const MAX_ARSC_BYTES: u64 = 64 << 20;
const MAX_ICON_BYTES: u64 = 1 << 20;
const PNG_MAGIC: [u8; 4] = [0x89, b'P', b'N', b'G'];

/// 整个 APK 的目录信息，供需要多次读取的调用方复用
pub struct ApkIndex {
    pub size: u64,
    pub entries: Vec<ZipEntry>,
}

/// 读文件尾部和中央目录
pub fn index_apk(source: &mut dyn ByteSource) -> Result<ApkIndex, String> {
    let size = source.len();
    let tail_len = TAIL_BYTES.min(size);
    let tail = source.read(size - tail_len, tail_len)?;
    let (mut cd_offset, mut cd_size, zip64) =
        parse_eocd(&tail).ok_or("不是有效的 APK：找不到 zip 结束记录")?;
    if let Some(at) = zip64 {
        let record = source.read(at, 56)?;
        (cd_offset, cd_size) = parse_zip64_eocd(&record).ok_or("APK 的 ZIP64 结束记录无法解析")?;
    }
    if cd_offset >= size {
        return Err(format!("APK 的 zip 目录偏移越界（{cd_offset} >= {size}）"));
    }
    let cd_len = cd_size.saturating_add(CD_SLACK).min(size - cd_offset);
    let cd = source.read(cd_offset, cd_len)?;
    let entries = parse_central_directory(&cd);
    if entries.is_empty() {
        return Err("APK 的 zip 目录是空的".to_string());
    }
    Ok(ApkIndex { size, entries })
}

/// 读取若干条目的内容，顺序与传入的一致；读不到的条目为 `None`
pub fn read_entries(
    source: &mut dyn ByteSource,
    entries: &[&ZipEntry],
) -> Result<Vec<Option<Vec<u8>>>, String> {
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    // 本地文件头的扩展字段长度事先不知道，多读一小段余量
    let ranges: Vec<(u64, u64)> = entries
        .iter()
        .map(|entry| {
            (
                entry.lho,
                30 + entry.name.len() as u64 + entry.csize + LFH_SLACK,
            )
        })
        .collect();
    let parts = source.read_many(&ranges)?;
    Ok(parts
        .into_iter()
        .zip(entries)
        .map(|(buf, entry)| extract(&buf, entry))
        .collect())
}

/// 读取整个 APK 的显示名与图标
pub fn read_apk(source: &mut dyn ByteSource, want_icon: bool) -> Result<ApkMeta, String> {
    let index = index_apk(source)?;
    let find = |name: &str, limit: u64| {
        index
            .entries
            .iter()
            .find(|entry| entry.name == name && entry.csize <= limit)
    };
    let manifest = find("AndroidManifest.xml", MAX_MANIFEST_BYTES);
    let resources = find("resources.arsc", MAX_ARSC_BYTES);
    let blobs = read_entries(
        source,
        [manifest, resources]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .as_slice(),
    )?;
    let manifest = manifest.zip(blobs.first().cloned().flatten());
    let resources = resources.zip(blobs.get(1).cloned().flatten());

    let info = manifest
        .and_then(|(_, bytes)| parse_binary_xml(&bytes))
        .map(|xml| read_manifest(&xml));
    let Some(info) = info else {
        return Ok(ApkMeta::default());
    };
    let table = resources
        .as_ref()
        .and_then(|(_, bytes)| ResourceTable::parse(bytes));
    let label = [&info.launcher_label, &info.app_label]
        .into_iter()
        .flatten()
        .find_map(|value| match value {
            Value::Literal(text) => Some(clean_label(text)),
            Value::Resource(id) => table.as_ref().and_then(|table| table.string(*id)),
        });
    let icon_png = if want_icon {
        pick_icon(source, &index, &info, table.as_ref())
    } else {
        None
    };
    Ok(ApkMeta { label, icon_png })
}

fn pick_icon(
    source: &mut dyn ByteSource,
    index: &ApkIndex,
    info: &ManifestInfo,
    table: Option<&ResourceTable<'_>>,
) -> Option<Vec<u8>> {
    let path = [&info.launcher_icon, &info.app_icon]
        .into_iter()
        .flatten()
        .find_map(|value| match value {
            Value::Literal(text) => Some(text.clone()),
            Value::Resource(id) => table.and_then(|table| table.icon_path(*id)),
        })?;
    let entry = index
        .entries
        .iter()
        .find(|entry| entry.name == path && entry.csize <= MAX_ICON_BYTES)?;
    let bytes = read_entries(source, &[entry]).ok()?.pop().flatten()?;
    (bytes.starts_with(&PNG_MAGIC)).then_some(bytes)
}

/// 应用名清理：去掉首尾空白和换行，最长保留 80 个字符
#[must_use]
pub fn clean_label(label: &str) -> String {
    let cleaned: String = label.split_whitespace().collect::<Vec<_>>().join(" ");
    cleaned.chars().take(80).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // ------------------------------------------------------------ 构造工具

    fn le16(value: u16) -> [u8; 2] {
        value.to_le_bytes()
    }
    fn le32(value: u32) -> [u8; 4] {
        value.to_le_bytes()
    }

    fn chunk(kind: u16, header: &[u8], body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(le16(kind));
        // 块头自身 8 字节：type(2) headerSize(2) size(4)
        out.extend(le16(u16::try_from(8 + header.len()).unwrap()));
        out.extend(le32(u32::try_from(8 + header.len() + body.len()).unwrap()));
        out.extend(header);
        out.extend(body);
        out
    }

    /// 字符串池：UTF-16LE 或 UTF-8 两种编码
    fn string_pool(strings: &[&str], utf8: bool) -> Vec<u8> {
        let mut offsets = Vec::new();
        let mut data = Vec::new();
        for text in strings {
            offsets.extend(le32(u32::try_from(data.len()).unwrap()));
            if utf8 {
                let bytes = text.as_bytes();
                data.push(u8::try_from(text.chars().count()).unwrap());
                data.push(u8::try_from(bytes.len()).unwrap());
                data.extend(bytes);
                data.push(0);
            } else {
                let units: Vec<u16> = text.encode_utf16().collect();
                data.extend(le16(u16::try_from(units.len()).unwrap()));
                for unit in units {
                    data.extend(le16(unit));
                }
                data.extend(le16(0));
            }
        }
        let start = 28 + offsets.len();
        let mut header = Vec::new();
        header.extend(le32(u32::try_from(strings.len()).unwrap()));
        header.extend(le32(0));
        header.extend(le32(if utf8 { 1 << 8 } else { 0 }));
        header.extend(le32(u32::try_from(start).unwrap()));
        header.extend(le32(0));
        chunk(0x0001, &header, &[offsets, data].concat())
    }

    const NS: u32 = 0; // 字符串池 0 号是 android 命名空间

    /// 开始元素。属性写成 `(名字下标, rawValue 或 NONE, dataType, data)`
    fn start(name: u32, attrs: &[(u32, u32, u8, u32)]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend(le32(NONE));
        body.extend(le32(name));
        body.extend(le16(20)); // attrStart
        body.extend(le16(20)); // attrSize
        body.extend(le16(u16::try_from(attrs.len()).unwrap()));
        body.extend(le16(0));
        body.extend(le16(0));
        body.extend(le16(0));
        for &(attr_name, raw, data_type, data) in attrs {
            body.extend(le32(NS));
            body.extend(le32(attr_name));
            body.extend(le32(raw));
            body.extend(le16(8));
            body.push(0);
            body.push(data_type);
            body.extend(le32(data));
        }
        chunk(0x0102, &[le32(0), le32(0)].concat(), &body)
    }

    fn end(name: u32) -> Vec<u8> {
        chunk(
            0x0103,
            &[le32(0), le32(0)].concat(),
            &[le32(NONE), le32(name)].concat(),
        )
    }

    fn xml(parts: &[Vec<u8>]) -> Vec<u8> {
        let body = parts.concat();
        chunk(0x0003, &[], &body)
    }

    // 字符串池下标的约定（与真实清单无关，只是为了测试好写）
    const S_MANIFEST: u32 = 1;
    const S_APPLICATION: u32 = 2;
    const S_ACTIVITY: u32 = 3;
    const S_FILTER: u32 = 4;
    const S_ACTION: u32 = 5;
    const S_CATEGORY: u32 = 6;
    const S_PACKAGE: u32 = 7;
    const S_LABEL: u32 = 8;
    const S_ICON: u32 = 9;
    const S_NAME: u32 = 10;
    const S_ENABLED: u32 = 11;
    const S_MAIN: u32 = 12;
    const S_LAUNCHER: u32 = 13;
    const S_COM_EXAMPLE: u32 = 14;
    const S_APP_NAME: u32 = 15;
    const S_FALSE: u32 = 17;

    fn manifest_strings() -> Vec<u8> {
        string_pool(
            &[
                ANDROID_NS,
                "manifest",
                "application",
                "activity",
                "intent-filter",
                "action",
                "category",
                "package",
                "label",
                "icon",
                "name",
                "enabled",
                MAIN_ACTION,
                LAUNCHER_CATEGORY,
                "com.example.app",
                "示例应用",
                "res/mipmap-xxhdpi/ic.png",
                "false",
            ],
            true,
        )
    }

    /// 一个带启动入口的清单：application 用字面量名称，启动界面用资源引用，图标是类型 2 的资源
    fn sample_manifest(launcher_label: Option<(u8, u32)>) -> Vec<u8> {
        let app_attrs = [
            (S_LABEL, S_APP_NAME, 0x03, 0),
            (S_ICON, NONE, 0x01, 0x7F02_0000),
        ];
        let launcher_label = launcher_label.unwrap_or((0x03, S_APP_NAME));
        xml(&[
            manifest_strings(),
            start(S_MANIFEST, &[(S_PACKAGE, S_COM_EXAMPLE, 0x03, 0)]),
            start(S_APPLICATION, &app_attrs),
            start(
                S_ACTIVITY,
                &[(S_LABEL, NONE, launcher_label.0, launcher_label.1)],
            ),
            start(S_FILTER, &[]),
            start(S_ACTION, &[(S_NAME, S_MAIN, 0x03, 0)]),
            end(S_ACTION),
            start(S_CATEGORY, &[(S_NAME, S_LAUNCHER, 0x03, 0)]),
            end(S_CATEGORY),
            end(S_FILTER),
            end(S_ACTIVITY),
            end(S_APPLICATION),
            end(S_MANIFEST),
        ])
    }

    /// 资源表：一个包、类型 1（string）。每个 `(配置, 字符串)` 各占一个类型块，条目下标都是 0
    fn sample_arsc(values: &[(Vec<u8>, &str)]) -> Vec<u8> {
        let strings: Vec<&str> = values.iter().map(|(_, text)| *text).collect();
        let global = string_pool(&strings, true);
        let type_pool = string_pool(&["string"], false);
        let key_pool = string_pool(&["app_name"], false);
        let types: Vec<Vec<u8>> = values
            .iter()
            .enumerate()
            .map(|(index, (config, _))| {
                type_chunk(
                    1,
                    config,
                    &le32(0),
                    &entry(0, TYPE_STR, u32::try_from(index).unwrap()),
                )
            })
            .collect();
        table(&global, &type_pool, &key_pool, &types)
    }

    fn config(language: &[u8], country: &[u8], density: u16) -> Vec<u8> {
        let mut config = vec![0u8; 64];
        config[0..4].copy_from_slice(&le32(64));
        config[8..8 + language.len()].copy_from_slice(language);
        config[10..10 + country.len()].copy_from_slice(country);
        config[14..16].copy_from_slice(&le16(density));
        config
    }

    struct Memory(Vec<u8>);

    impl ByteSource for Memory {
        fn len(&self) -> u64 {
            self.0.len() as u64
        }
        fn read(&mut self, start: u64, len: u64) -> Result<Vec<u8>, String> {
            let size = u64::try_from(self.0.len()).unwrap_or(u64::MAX);
            if start >= size && len > 0 {
                return Err("range out of bounds".to_string());
            }
            let end = start
                .checked_add(len)
                .ok_or("range out of bounds")?
                .min(size);
            #[allow(
                clippy::cast_possible_truncation,
                reason = "内存测试源的长度远小于 usize 上限"
            )]
            self.0
                .get(start as usize..end as usize)
                .map(<[u8]>::to_vec)
                .ok_or_else(|| "range out of bounds".to_string())
        }
    }

    fn deflate_bytes(data: &[u8]) -> Vec<u8> {
        use flate2::Compression;
        use flate2::write::DeflateEncoder;
        use std::io::Write;
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    /// 拼一个最简 zip：本地头用同样的名字，扩展字段留空
    fn build_zip(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
        fn u16_of(value: usize) -> u16 {
            u16::try_from(value).unwrap()
        }
        fn u32_of(value: usize) -> u32 {
            u32::try_from(value).unwrap()
        }
        struct Entry {
            #[expect(dead_code, reason = "只为了和 ZipEntry 字段对齐才存下来")]
            name: String,
            method: u16,
            csize: usize,
            usize_: usize,
            crc: u32,
            lho: usize,
        }
        let mut out = Vec::new();
        let mut central = Vec::new();
        for &(name, data, compressed) in files {
            let body = if compressed {
                deflate_bytes(data)
            } else {
                data.to_vec()
            };
            let entry = Entry {
                name: name.into(),
                method: u16::from(compressed) * 8,
                csize: body.len(),
                usize_: data.len(),
                crc: crc32(data),
                lho: out.len(),
            };
            // 本地文件头 30 字节 + 名字
            out.extend(le32(LFH_SIG));
            out.extend(le16(20)); // version needed
            out.extend(le16(0)); // flags
            out.extend(le16(entry.method));
            out.extend(le16(0)); // 修改时间
            out.extend(le16(0)); // 修改日期
            out.extend(le32(entry.crc));
            out.extend(le32(u32_of(entry.csize)));
            out.extend(le32(u32_of(entry.usize_)));
            out.extend(le16(u16_of(name.len())));
            out.extend(le16(0)); // extra len
            out.extend(name.as_bytes());
            out.extend(&body);

            // 中央目录记录 46 字节 + 名字
            central.extend(le32(CD_SIG));
            central.extend(le16(20)); // version made by
            central.extend(le16(20)); // version needed
            central.extend(le16(0)); // flags
            central.extend(le16(entry.method));
            central.extend(le16(0)); // 修改时间
            central.extend(le16(0)); // 修改日期
            central.extend(le32(entry.crc));
            central.extend(le32(u32_of(entry.csize)));
            central.extend(le32(u32_of(entry.usize_)));
            central.extend(le16(u16_of(name.len())));
            central.extend(le16(0)); // extra len
            central.extend(le16(0)); // comment len
            central.extend(le16(0)); // 磁盘号
            central.extend(le16(0)); // 内部属性
            central.extend(le32(0)); // 外部属性
            central.extend(le32(u32_of(entry.lho)));
            central.extend(name.as_bytes());
        }
        let cd_offset = out.len();
        out.extend(&central);
        // 结束记录 22 字节
        out.extend(le32(EOCD_SIG));
        out.extend(le16(0));
        out.extend(le16(0));
        out.extend(le16(u16_of(files.len())));
        out.extend(le16(u16_of(files.len())));
        out.extend(le32(u32_of(central.len())));
        out.extend(le32(u32_of(cd_offset)));
        out.extend(le16(0));
        out
    }

    fn crc32(data: &[u8]) -> u32 {
        // 标准 CRC-32，测试里只需要一个稳定的值
        let mut crc = 0xFFFF_FFFFu32;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    0xEDB8_8320 ^ (crc >> 1)
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    fn png() -> Vec<u8> {
        let mut bytes = PNG_MAGIC.to_vec();
        bytes.extend_from_slice(b"\r\n\x1a\nfake");
        bytes
    }

    // ------------------------------------------------------------ 测试

    #[test]
    fn zip_directory_and_extraction() {
        let stored = b"plain bytes".to_vec();
        let packed = b"compress me compress me compress me".to_vec();
        let zip = build_zip(&[("a.txt", &stored, false), ("dir/b.txt", &packed, true)]);
        let mut source = Memory(zip);
        let index = index_apk(&mut source).unwrap();
        let names: Vec<&str> = index.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["a.txt", "dir/b.txt"]);
        let blobs = read_entries(&mut source, &index.entries.iter().collect::<Vec<_>>()).unwrap();
        assert_eq!(blobs, [Some(stored), Some(packed)]);
        assert_eq!(index.size, source.0.len() as u64);
    }

    #[test]
    fn eocd_requires_consistent_comment_length() {
        let zip = build_zip(&[("x", b"y", false)]);
        let mut source = Memory(zip);
        let index = index_apk(&mut source).unwrap();
        assert_eq!(index.entries.len(), 1);
        // 一个字节都不是 zip
        assert!(parse_eocd(b"not a zip file at all, really").is_none());
    }

    #[test]
    fn central_directory_is_found_after_a_signing_block() {
        let zip = build_zip(&[("AndroidManifest.xml", b"<xml/>", false)]);
        // 在本地数据之后、中央目录之前塞一段“签名块”，并且不修正 EOCD 里的偏移，
        // 模拟个别打包工具的做法
        let eocd = zip.len() - 22;
        let cd_offset = u32::from_le_bytes(zip[eocd + 16..eocd + 20].try_into().unwrap()) as usize;
        let mut shifted = zip[..cd_offset].to_vec();
        shifted.extend(std::iter::repeat_n(0xABu8, 1024));
        shifted.extend(&zip[cd_offset..eocd]);
        shifted.extend(&zip[eocd..]);
        let index = index_apk(&mut Memory(shifted)).unwrap();
        assert_eq!(index.entries[0].name, "AndroidManifest.xml");
    }

    #[test]
    fn binary_xml_reads_launcher_label_from_resource() {
        // 启动界面的 label 是资源引用 0x7f010000；资源表里简体中文优先于默认值
        let xml_bytes = sample_manifest(Some((0x01, 0x7F01_0000)));
        let root = parse_binary_xml(&xml_bytes).unwrap();
        assert_eq!(root.name, "manifest");
        let info = read_manifest(&root);
        assert_eq!(info.package.as_deref(), Some("com.example.app"));
        assert_eq!(info.app_label, Some(Value::Literal("示例应用".into())));
        assert_eq!(info.launcher_label, Some(Value::Resource(0x7F01_0000)));

        let arsc = sample_arsc(&[
            (config(&[], &[], 160), "App"),
            (config(b"zh", b"CN", 640), "示例应用（高清）"),
            (config(b"en", &[], 640), "Example"),
        ]);
        let table = ResourceTable::parse(&arsc).unwrap();
        assert_eq!(table.string(0x7F01_0000), Some("示例应用（高清）".into()));
        assert_eq!(table.string(0x7F01_0001), None, "不存在的条目");
        assert_eq!(table.string(0x7F02_0000), None, "不存在的类型");

        // 没有简体中文时用默认值，而不是随便挑一个语言
        let only_default = sample_arsc(&[
            (config(&[], &[], 160), "App"),
            (config(b"en", &[], 640), "Example"),
        ]);
        assert_eq!(
            ResourceTable::parse(&only_default)
                .unwrap()
                .string(0x7F01_0000),
            Some("App".into())
        );
    }

    #[test]
    fn string_pool_handles_both_encodings_and_long_strings() {
        let long = "很".repeat(40);
        for utf8 in [true, false] {
            let pool = parse_string_pool(&string_pool(&["", "微信", &long], utf8)).unwrap();
            assert_eq!(
                pool,
                [Some(String::new()), Some("微信".into()), Some(long.clone())]
            );
        }
    }

    #[test]
    fn launcher_detection_ignores_disabled_and_non_launcher_activities() {
        // enabled=false 的启动界面不算；只有 LAUNCHER 分类的才算
        let bytes = xml(&[
            manifest_strings(),
            start(S_MANIFEST, &[(S_PACKAGE, S_COM_EXAMPLE, 0x03, 0)]),
            start(S_APPLICATION, &[]),
            start(
                S_ACTIVITY,
                &[
                    (S_ENABLED, S_FALSE, 0x03, 0),
                    (S_LABEL, S_APP_NAME, 0x03, 0),
                ],
            ),
            start(S_FILTER, &[]),
            start(S_CATEGORY, &[(S_NAME, S_LAUNCHER, 0x03, 0)]),
            end(S_CATEGORY),
            end(S_FILTER),
            end(S_ACTIVITY),
            end(S_APPLICATION),
            end(S_MANIFEST),
        ]);
        let root = parse_binary_xml(&bytes).unwrap();
        let info = read_manifest(&root);
        assert_eq!(info.launcher_label, None);
        assert!(root.first_child("application").is_some());
    }

    #[test]
    fn full_pipeline_returns_label_and_png_icon() {
        // 资源表里图标有两个取值：一个是 XML（读不了），一个是 PNG
        let strings: Vec<&str> = vec![
            "示例应用",
            "res/mipmap-anydpi-v26/ic.xml",
            "res/mipmap-xxhdpi/ic.png",
        ];
        let global = string_pool(&strings, true);
        let type_pool = string_pool(&["string", "mipmap"], false);
        let key_pool = string_pool(&["app_name", "ic_launcher"], false);
        // 类型 1（string）：条目 1 = 示例应用
        let string_entries = [entry(0, TYPE_STR, 0), entry(1, TYPE_STR, 0)].concat();
        let string_offsets = [le32(0), le32(16)].concat();
        // 类型 2（mipmap）：条目 0 在两种配置下各有取值
        let mipmap_default = entry(1, TYPE_STR, 1);
        let mipmap_xxhdpi = entry(1, TYPE_STR, 2);
        let type_string = type_chunk(1, &config(&[], &[], 0), &string_offsets, &string_entries);
        let type_anydpi = type_chunk(2, &config(&[], &[], 0xFFFE), &le32(0), &mipmap_default);
        let type_xxhdpi = type_chunk(2, &config(b"zh", b"CN", 640), &le32(0), &mipmap_xxhdpi);
        let arsc = table(
            &global,
            &type_pool,
            &key_pool,
            &[type_string, type_anydpi, type_xxhdpi],
        );

        let icon = png();
        let zip = build_zip(&[
            (
                "AndroidManifest.xml",
                &sample_manifest(Some((0x01, 0x7F01_0001))),
                true,
            ),
            ("resources.arsc", &arsc, false),
            ("res/mipmap-xxhdpi/ic.png", &icon, true),
        ]);
        let meta = read_apk(&mut Memory(zip.clone()), true).unwrap();
        assert_eq!(meta.label.as_deref(), Some("示例应用"));
        assert_eq!(meta.icon_png.as_deref(), Some(icon.as_slice()));

        let without_icon = read_apk(&mut Memory(zip), false).unwrap();
        assert_eq!(without_icon.label.as_deref(), Some("示例应用"));
        assert!(without_icon.icon_png.is_none());
    }

    fn entry(key: u32, data_type: u8, data: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(le16(8));
        out.extend(le16(0));
        out.extend(le32(key));
        out.extend(le16(8));
        out.push(0);
        out.push(data_type);
        out.extend(le32(data));
        out
    }

    fn type_chunk(id: u8, config: &[u8], offsets: &[u8], entries: &[u8]) -> Vec<u8> {
        let mut header = Vec::new();
        header.push(id);
        header.push(0);
        header.extend(le16(0));
        header.extend(le32(u32::try_from(offsets.len() / 4).unwrap()));
        header.extend(le32(
            u32::try_from(20 + config.len() + offsets.len()).unwrap(),
        ));
        // 配置（ResTable_config）属于块头的一部分，所以 headerSize = 20 + 配置长度
        header.extend(config);
        chunk(0x0201, &header, &[offsets, entries].concat())
    }

    fn table(global: &[u8], type_pool: &[u8], key_pool: &[u8], types: &[Vec<u8>]) -> Vec<u8> {
        let mut header = Vec::new();
        header.extend(le32(0x7F));
        header.extend([0u8; 256]);
        header.extend(le32(284));
        header.extend(le32(2));
        #[allow(
            clippy::cast_possible_truncation,
            reason = "测试里的字符串池只有几十个条目，不会超出 u32"
        )]
        header.extend(le32(284 + type_pool.len() as u32));
        header.extend(le32(2));
        let mut body = Vec::new();
        body.extend(type_pool);
        body.extend(key_pool);
        for ty in types {
            body.extend(ty);
        }
        let package = chunk(0x0200, &header, &body);
        chunk(0x0002, &le32(1), &[global, &package].concat())
    }

    #[test]
    fn garbage_input_never_panics() {
        let empty = Vec::new();
        assert!(parse_binary_xml(&empty).is_none());
        assert!(ResourceTable::parse(&empty).is_none());
        assert!(parse_string_pool(&[0xFF; 40]).is_none());
        let mut source = Memory(vec![0x50; 40]);
        assert!(index_apk(&mut source).is_err());
        assert_eq!(clean_label("  示例\n应用  "), "示例 应用");
        assert_eq!(clean_label(&"长".repeat(100)).chars().count(), 80);
    }

    #[test]
    #[allow(
        clippy::similar_names,
        reason = "csize/usize 这些名字来自 zip 规范本身，测试要与字段一一对应"
    )]
    fn zip64_extra_fields_are_honoured() {
        // ZIP64 扩展：三个 8 字节字段，依次替换被截成哨兵值的压缩长度、原始长度、本地头偏移
        let mut extra = Vec::new();
        extra.extend(le16(0x0001));
        extra.extend(le16(24));
        extra.extend(&5u64.to_le_bytes());
        extra.extend(&900u64.to_le_bytes());
        extra.extend(&7u64.to_le_bytes());
        let (csize, usize_, lho) = zip64_fields(Some(&extra), NO_ENTRY32, NO_ENTRY32, NO_ENTRY32);
        assert_eq!((csize, usize_, lho), (5, 900, 7));
        // 没被截断的字段保持原值，扩展里也不会有对应的那 8 个字节
        let mut shorter = Vec::new();
        shorter.extend(le16(0x0001));
        shorter.extend(le16(16));
        shorter.extend(&5u64.to_le_bytes());
        shorter.extend(&900u64.to_le_bytes());
        let (short_csize, short_usize, short_lho) =
            zip64_fields(Some(&shorter), NO_ENTRY32, NO_ENTRY32, 7);
        assert_eq!((short_csize, short_usize, short_lho), (5, 900, 7));

        // 中央目录里的一条记录：名字 1 字节，带上面的扩展字段
        let mut cd = Vec::new();
        cd.extend(le32(CD_SIG));
        cd.extend(le16(20)); // version made by
        cd.extend(le16(20)); // version needed
        cd.extend(le16(0)); // flags
        cd.extend(le16(8)); // method
        cd.extend(le16(0)); // 修改时间
        cd.extend(le16(0)); // 修改日期
        cd.extend(le32(0)); // CRC
        cd.extend(le32(NO_ENTRY32)); // csize
        cd.extend(le32(NO_ENTRY32)); // usize
        cd.extend(le16(1)); // name len
        cd.extend(le16(u16::try_from(extra.len()).unwrap())); // extra len
        cd.extend(le16(0)); // comment len
        cd.extend(le16(0)); // 磁盘号
        cd.extend(le16(0)); // 内部属性
        cd.extend(le32(0)); // 外部属性
        cd.extend(le32(NO_ENTRY32)); // 本地头偏移
        cd.extend(b"x");
        cd.extend(&extra);
        let entries = parse_central_directory(&cd);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "x");
        assert_eq!(entries[0].lho, 7);
        assert_eq!(entries[0].csize, 5);
        assert_eq!(entries[0].usize_, 900);
    }
}
