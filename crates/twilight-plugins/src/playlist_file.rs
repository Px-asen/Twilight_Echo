//! Dedicated first-party file parser. Its realm gets bytes and text codecs; there is
//! no module loader, filesystem, shell, provider, or network bridge.
use crate::{PluginError, Result};
use encoding_rs::{Encoding, UTF_16BE, UTF_16LE};
use rquickjs::{CatchResultExt, Context, Exception, Function, Runtime, TypedArray};
use serde_json::Value;
use std::{
    fs::File,
    io::Read,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
pub const MAX_BYTES: usize = 8 * 1024 * 1024;

fn encoding(label: &str) -> Option<&'static Encoding> {
    match label.trim().to_ascii_lowercase().as_str() {
        "utf16-le" | "utf16le" | "ucs2" | "ucs-2" => Some(UTF_16LE),
        "utf16-be" | "utf16be" => Some(UTF_16BE),
        l => Encoding::for_label(l.as_bytes()),
    }
}
/// Called on a blocking worker with a path obtained from the OS picker. The filename is
/// used to resolve relative member locations, never as authority to open those locations.
pub fn read_selected(path: &Path, cancel: Arc<AtomicBool>) -> Result<Value> {
    if cancel.load(Ordering::Acquire) {
        return Err(PluginError::Other("读取已取消".into()));
    }
    let mut f = File::open(path)?;
    let meta = f.metadata()?;
    if !meta.is_file() || meta.len() > MAX_BYTES as u64 {
        return Err(PluginError::InvalidInput(
            "歌单文件超过 8 MiB 上限或不是普通文件".into(),
        ));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    f.by_ref().take(meta.len() + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != meta.len() {
        return Err(PluginError::InvalidInput(
            "文件在读取期间发生变化，请重新选择".into(),
        ));
    }
    parse(bytes, path.to_string_lossy().as_ref(), cancel)
}
fn parse(bytes: Vec<u8>, name: &str, cancel: Arc<AtomicBool>) -> Result<Value> {
    if bytes.len() > MAX_BYTES {
        return Err(PluginError::InvalidInput("歌单文件超过 8 MiB 上限".into()));
    }
    let rt = Runtime::new().map_err(|e| PluginError::Runtime(e.to_string()))?;
    rt.set_memory_limit(256 * 1024 * 1024);
    rt.set_max_stack_size(4 * 1024 * 1024);
    rt.set_interrupt_handler(Some(Box::new(move || cancel.load(Ordering::Acquire))));
    let cx = Context::full(&rt).map_err(|e| PluginError::Runtime(e.to_string()))?;
    cx.with(|c| {
        let error = |e: rquickjs::Error| PluginError::Runtime(e.to_string());
        let g = c.globals();
        g.set(
            "__importEncoding",
            Function::new(c.clone(), |label: String| encoding(&label).is_some()).map_err(error)?,
        )
        .map_err(error)?;
        g.set(
            "__importDecode",
            Function::new(
                c.clone(),
                |cx: rquickjs::Ctx<'_>,
                 a: TypedArray<'_, u8>,
                 label: String,
                 fatal: bool|
                 -> rquickjs::Result<String> {
                    let enc = encoding(&label)
                        .ok_or_else(|| Exception::throw_type(&cx, "不支持此文本编码"))?;
                    // No JS callback runs between borrowing the typed array and copying its decoded text.
                    let bytes = unsafe { a.as_bytes() }
                        .ok_or_else(|| Exception::throw_type(&cx, "无效的文件内容"))?;
                    let (text, _, had_error) = enc.decode(bytes);
                    if fatal && had_error {
                        return Err(Exception::throw_type(&cx, "无效的文本编码"));
                    }
                    Ok(text.into_owned())
                },
            )
            .map_err(error)?,
        )
        .map_err(error)?;
        c.eval::<(), _>(include_str!("../assets/playlist-file.js"))
            .catch(&c)
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
        let parse: Function = g.get("__importFile").map_err(error)?;
        let input = TypedArray::<u8>::new(c.clone(), bytes).map_err(error)?;
        let doc: String = parse
            .call((input, name))
            .catch(&c)
            .map_err(|e| PluginError::InvalidInput(e.to_string()))?;
        Ok(serde_json::from_str(&doc)?)
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn reads_original_formats_with_duplicate_order_relative_paths_and_encoding() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("岸边.m3u");
        let (raw, _, _) = encoding_rs::GB18030
            .encode("#EXTM3U\r\n#EXTINF:9,海 - 潮\r\ntrack.wav\r\n#EXTINF:9,海 - 潮\r\ntrack.wav");
        fs::write(&f, raw).unwrap();
        let v = read_selected(&f, Arc::default()).unwrap();
        assert_eq!(v["songs"].as_array().unwrap().len(), 2);
        assert_eq!(v["songs"][0], v["songs"][1]);
        assert_eq!(v["songs"][0]["title"], "潮");
        assert!(
            v["songs"][0]["locations"][0]
                .as_str()
                .unwrap()
                .ends_with("track.wav")
        );
        let csv = parse(
            "歌曲,歌手,时长\n潮,海,3:20".as_bytes().to_vec(),
            "evening.csv",
            Arc::default(),
        )
        .unwrap();
        assert_eq!(csv["songs"][0]["title"], "潮");
        assert!(csv["table"].is_object());
        let xml=b"<playlist><title>Shore</title><trackList><track><title>Tide</title><creator>Ocean</creator><location>file:///C:/Music/Tide.wav</location></track></trackList></playlist>".to_vec();
        let v = parse(xml, "evening.xspf", Arc::default()).unwrap();
        assert_eq!(v["name"], "Shore");
        assert_eq!(v["songs"][0]["artist"], "Ocean");
        assert!(parse(vec![0xff, 0x29], "x.m3u8", Arc::default()).is_err());
        assert!(parse(vec![0; MAX_BYTES + 1], "large.m3u", Arc::default()).is_err());
        assert!(
            parse(
                b"<!DOCTYPE playlist [<!ENTITY title 'unexpected'>]><playlist/>".to_vec(),
                "unsafe.xspf",
                Arc::default()
            )
            .is_err()
        );
    }
    #[test]
    fn enforces_the_exact_occurrence_limit_without_deduplication() {
        let bytes = "same.wav\n".repeat(20_000).into_bytes();
        let v = parse(bytes.clone(), "limit.m3u8", Arc::default()).unwrap();
        assert_eq!(v["songs"].as_array().unwrap().len(), 20_000);
        let mut oversized = bytes;
        oversized.extend_from_slice(b"same.wav\n");
        let error = parse(oversized, "over.m3u8", Arc::default()).unwrap_err();
        assert!(error.to_string().contains("20,000"));
    }
}
