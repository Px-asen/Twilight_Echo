//! Read only project.json metadata below known Steam roots or explicitly submitted local folders.
//! The pinned plugin receives a catalog view and ID-based controls, never fs, processes or sockets.
use super::official_bili::between;
use crate::{PluginError, Result, TwilightPluginManifest, TwilightPluginPermission as P};
use rquickjs::{Ctx, Function};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::{
    collections::HashSet,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
pub const ID: &str = "com.twilightecho.tool.wallpaper-engine";
#[path="wallpaper_resources.rs"] mod resources;
#[path = "wallpaper_steam.rs"]
mod steam;
pub use resources::{Page, Resources, ResourceResponse, ORIGIN};
pub(super) fn entry(m: &TwilightPluginManifest, root: &Path) -> Result<Option<(PathBuf, String)>> {
    let Some((path, mut s)) = super::official_transport::pinned_entry_permissions(
        m,
        root,
        ID,
        "2.1.0",
        "fe050d088733f42287fcf61524480fa5ebfe0355017f0f94545dcd0a39db37e7",
        &[P::FilesystemRead, P::Settings, P::UiInject],
    )?
    else {
        return Ok(None);
    };
    // Reuse the fixed HTTP handler's own clamp/enum rules without opening its server.
    let a=s.find("          if (payload.scrim != null)").ok_or_else(||PluginError::Runtime("WE layout boundary".into()))?;
    let b=a+s[a..].find("          await applyWallpaper(item").ok_or_else(||PluginError::Runtime("WE apply boundary".into()))?;
    let update=format!("function updateLayout(values,geometryOnly){{let payload=geometryOnly?{{offsetX:values.offsetX,offsetY:values.offsetY,offsetZ:values.offsetZ,zoom:values.zoom}}:values;{};publishLayout()}}", &s[a..b]);
    between(&mut s, "import { execFileSync }", "const WE_APPID", "import {parseUserPropDefs,filterKnownOverrides,entryDirPrefix} from './lib/we-props.js';\n")?;
    between(&mut s, "const WWGL_DIR", "function log(", "")?;
    between(
        &mut s,
        "function registrySteamPath()",
        "function filterWallpapers(",
        r#"
const TYPE_LABEL={video:'视频',scene:'场景',web:'网页',application:'应用'};
let installDir=null;
function findWeInstall(){return installDir}
function scanWallpapers(force=false){if(!force && cache.at && Date.now()-cache.at<CACHE_TTL_MS)return cache.items;
 const catalog=JSON.parse(globalThis.__we_scan());installDir=catalog.install;cache={at:Date.now(),items:catalog.items};return cache.items}
function findWallpaper(id,force=false){return scanWallpapers(force).find(i=>i.id===id)}
"#,
    )?;
    between(
        &mut s,
        "const SERVER_PORT",
        "async function persist()",
        r#"
async function applyWallpaper(item){
 const err=globalThis.__we_apply(item.id);
 if(err)throw new Error(err);
 state.selected=item.id;state.paused=false;state.interactive=false;state.lastProject=item.projectPath;
 state.lastTitle=item.title;state.rev=(Number(state.rev)||0)+1;publishLayout();publishProperties(item);await persist();
}
"#,
    )?;
    s = s
        .replace("  ensureServer()", "")
        .replace("  closeServer()", "")
        .replace("async () => buildForm()", "async () => {cache.at=0;return buildForm()}")
        .replace(
            "state.lastProject && exists(state.lastProject)",
            "state.lastProject",
        )
        .replace(
            "state.paused = true\n",
            "globalThis.__we_control('pause'); state.paused = true\n",
        )
        .replace(
            "state.paused = false\n        state.rev",
            "globalThis.__we_control('resume'); state.paused = false\n        state.rev",
        )
        .replace(
            "state.selected = ''\n",
            "globalThis.__we_control('stop'); state.selected = ''\n",
        );
    s = s.replace(
        "壁纸与原画/1080P/720P、填充/暗化在 外观 → 动态壁纸 选择",
        "在外观 → 动态壁纸选择视频、网页或场景，调整画质、构图和壁纸属性。",
    );
    s=s.replace("context.twilight.ui.onCommand('we.settings.save', async (values = {}) => {","const saveWeSettings=async (values={})=>{");
    between(&mut s,"    return { message, form: buildForm(message) }","  if (state.autoApply",r#"    return { message, form: buildForm(message) }
  };
  context.twilight.ui.onCommand('we.settings.save',saveWeSettings);
  registerWallpaperAppearance({register:(name,fn)=>context.twilight.ui.onCommand(name,fn),state:()=>state,items:scanWallpapers,filter:filterWallpapers,label:labelFor,apply:applyWallpaper,save:saveWeSettings,persist,update:updateLayout,props:wallpaperProperties,publish:publishProperties,control:(op)=>globalThis.__we_control(op)});
"#)?;
    s.push_str(r#"
function publishLayout(){globalThis.__we_layout(JSON.stringify({fit:state.fit,quality:state.quality,scrim:Number(state.scrim),offsetX:Number(state.offsetX),offsetY:Number(state.offsetY),offsetZ:Number(state.offsetZ),zoom:Number(state.zoom),miniCover:state.miniCover!==false,playbackBg:state.playbackBg!==false}))}
function wallpaperProperties(item){
 if(!item||!['web','scene'].includes(item.type))return {ok:true,id:item?.id||'',props:[],overrides:{}};
 const data=JSON.parse(globalThis.__we_project(item.id));const overrides=filterKnownOverrides(data.project,state.userProps?.[item.id]||{});
 return {ok:true,id:item.id,props:parseUserPropDefs(data.project,overrides,{filePrefix:entryDirPrefix(data.project?.file),listFiles:data.files}),overrides};
}
function publishProperties(item){globalThis.__we_properties(JSON.stringify(wallpaperProperties(item||findWallpaper(state.selected))))}
"#);
    s.push_str(&update);s.push('\n');s.push_str(include_str!("we_appearance.mjs"));
    Ok(Some((path, s)))
}
#[derive(Debug,Clone,PartialEq,serde::Deserialize)]
#[serde(rename_all="camelCase")]
pub struct VideoLayout{pub fit:String,pub quality:String,pub scrim:f32,pub offset_x:f32,pub offset_y:f32,pub offset_z:f32,pub zoom:f32,#[serde(default="enabled")] pub mini_cover:bool,#[serde(default="enabled")] pub playback_bg:bool}
fn enabled()->bool{true}
impl Default for VideoLayout{fn default()->Self{Self{fit:"cover".into(),quality:"original".into(),scrim:20.,offset_x:0.,offset_y:0.,offset_z:0.,zoom:100.,mini_cover:true,playback_bg:true}}}
#[derive(Clone)]
pub struct Clip {
    pub id: String,
    pub title: String,
    pub file: Arc<File>,
    pub paused: bool,
    pub layout:VideoLayout,
}
#[derive(Clone)]
struct Item {
    id: String,
    title: String,
    kind: String,
    dir: PathBuf,
    file: String,
    workshop: String,
    preview: String,
}
#[derive(Default)]
struct State {
    folders: Vec<PathBuf>,
    items: Vec<Item>,
    clip: Option<Clip>,
    page: Option<Page>,
}
#[derive(Clone)]
pub(super) struct Catalog {
    inner: Arc<Mutex<State>>,
    isolated: bool,
    grants_file: PathBuf,
    runtime: PathBuf,
}
fn local_dir(p: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        use windows::{
            Win32::{
                Storage::FileSystem::GetDriveTypeW,
                System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE},
            },
            core::PCWSTR,
        };
        let Some(Component::Prefix(prefix)) = p.components().next() else {
            return false;
        };
        let Prefix::Disk(drive) = prefix.kind() else {
            return false;
        };
        let root = [drive as u16, 58, 92, 0];
        if !matches!(
            unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) },
            DRIVE_FIXED | DRIVE_REMOVABLE
        ) {
            return false;
        }
    }
    p.is_absolute()
        && p.parent().is_some()
        && !p
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
}
fn safe_tree(p: &Path) -> bool {
    p.ancestors()
        .filter(|a| a.parent().is_some())
        .all(safe_node)
}
fn safe_node(p: &Path) -> bool {
    let Ok(m) = p.symlink_metadata() else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    !m.file_type().is_symlink()
}
fn text(path: &Path, limit: usize) -> Option<String> {
    if !safe_node(path) {
        return None;
    }
    let f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    if len > limit as u64 {
        return None;
    }
    let mut b = Vec::new();
    f.take(limit as u64 + 1).read_to_end(&mut b).ok()?;
    if b.len() > limit {
        return None;
    }
    String::from_utf8(b).ok()
}
fn steam_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = std::env::var_os("STEAM_ROOT")
        .into_iter()
        .map(PathBuf::from)
        .collect();
    #[cfg(windows)]
    {
        use windows_registry::{CURRENT_USER, LOCAL_MACHINE};
        for (key, path, name) in [
            (CURRENT_USER, r"Software\Valve\Steam", "SteamPath"),
            (
                LOCAL_MACHINE,
                r"SOFTWARE\WOW6432Node\Valve\Steam",
                "InstallPath",
            ),
        ] {
            if let Ok(p) = key.open(path).and_then(|k| k.get_string(name)) {
                roots.push(p.into())
            }
        }
        for drive in ['C', 'D', 'E', 'F'] {
            for path in [
                r"Program Files (x86)\Steam",
                r"Program Files\Steam",
                "Steam",
                "SteamLibrary",
            ] {
                roots.push(PathBuf::from(format!(r"{drive}:\{path}")))
            }
        }
    }
    let mut all = Vec::new();
    for r in roots
        .iter()
        .filter(|p| local_dir(p) && safe_tree(p) && p.is_dir())
    {
        all.push(r.clone());
        if let Some(vdf) = text(&r.join("steamapps/libraryfolders.vdf"), 1024 * 1024) {
            for l in vdf.lines().take(4096) {
                let mut it = l.split('"');
                it.next();
                if it.next() != Some("path") {
                    continue;
                };
                it.next();
                if let Some(s) = it.next() {
                    let p = PathBuf::from(s.replace(r"\\", r"\"));
                    if local_dir(&p) && safe_tree(&p) && p.is_dir() {
                        all.push(p)
                    }
                }
            }
        }
    }
    all.sort();
    all.dedup();
    all
}
fn display(p: &Path) -> String {
    p.to_string_lossy()
        .strip_prefix(r"\\?\")
        .unwrap_or(&p.to_string_lossy())
        .to_string()
}
fn collect(
    root: &Path,
    depth: u8,
    out: &mut Vec<Item>,
    seen: &mut HashSet<PathBuf>,
    workshop: &str,
    budget: &mut usize,
) {
    if *budget == 0 || out.len() >= 2048 || !safe_tree(root) || !root.is_dir() {
        return;
    }
    *budget -= 1;
    let Ok(dir) = root.canonicalize() else { return };
    let project = dir.join("project.json");
    if project.exists() {
        if !seen.insert(dir.clone()) {
            return;
        }
        let Some(raw) = text(&project, 1024 * 1024) else {
            return;
        };
        let Ok(v) = serde_json::from_str::<Value>(raw.trim_start_matches('\u{feff}')) else {
            return;
        };
        let Some(file) = v["file"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() < 1024)
        else {
            return;
        };
        let kind = v["type"].as_str().unwrap_or("scene").to_lowercase();
        let title = v["title"]
            .as_str()
            .unwrap_or_else(|| dir.file_name().and_then(|v| v.to_str()).unwrap_or("壁纸"))
            .trim()
            .chars()
            .take(160)
            .collect();
        let id = format!(
            "{:x}",
            Sha1::digest(display(&dir).to_lowercase().as_bytes())
        )[..16]
            .to_string();
        out.push(Item {
            id,
            title,
            kind,
            dir,
            file: file.into(),
            workshop: workshop.into(),
            preview: v["preview"].as_str().unwrap_or("").into(),
        });
        return;
    }
    if depth == 0 {
        return;
    }
    let Ok(entries) = root.read_dir() else { return };
    for entry in entries.take(4096).flatten() {
        if *budget == 0 {
            break;
        }
        let f = entry.file_name();
        let name = f.to_string_lossy();
        if name.starts_with('.') || name == "templates" {
            continue;
        }
        collect(&entry.path(), depth - 1, out, seen, workshop, budget)
    }
}
impl Catalog {
    #[cfg(test)]
    pub fn new(isolated: bool, data_dir: &Path) -> Self {
        Self::with_runtime(isolated,data_dir,Path::new(""))
    }
    pub fn with_runtime(isolated: bool, data_dir: &Path, plugin_root: &Path) -> Self {
        let grants_file = data_dir.join("host-approved-wallpaper-folders.json");
        let folders = text(&grants_file, 16 * 1024)
            .and_then(|s| serde_json::from_str::<Vec<PathBuf>>(&s).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|p| local_dir(p))
            .take(8)
            .collect();
        Self {
            isolated,
            grants_file,
            runtime: plugin_root.join("lib/webwallgl"),
            inner: Arc::new(Mutex::new(State {
                folders,
                ..Default::default()
            })),
        }
    }
    pub fn authorize(&self, raw: &str) -> Result<()> {
        if raw.len() > 4096 {
            return Err(PluginError::InvalidInput("壁纸目录过长".into()));
        }
        let mut dirs = Vec::new();
        let approved = self.inner.lock().unwrap().folders.clone();
        for part in raw.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            let p = PathBuf::from(part);
            if dirs.len() >= 8
                || (!approved.contains(&p) && (!local_dir(&p) || !safe_tree(&p) || !p.is_dir()))
            {
                return Err(PluginError::InvalidInput(
                    "额外壁纸目录必须是存在的本机文件夹（最多 8 个）；不支持网络、磁盘根目录或链接"
                        .into(),
                ));
            }
            dirs.push(p)
        }
        let mut catalog = self.inner.lock().unwrap();
        if catalog.folders != dirs {
            crate::package::atomic_write_text(&self.grants_file, &serde_json::to_string(&dirs)?)?;
            catalog.folders = dirs;
        }
        Ok(())
    }
    fn scan(&self) -> Value {
        if self.isolated {
            return self.scan_with_steam(vec![], &[]);
        }
        self.scan_with_steam(steam_roots(), &steam::active_subscriptions())
    }
    fn scan_with_steam(&self, roots: Vec<PathBuf>, subscriptions: &[String]) -> Value {
        let mut paths = Vec::new();
        let mut install = None;
        for r in roots {
            let d = r.join("steamapps/common/wallpaper_engine");
            if safe_tree(&d) && d.is_dir() {
                install = Some(display(&d));
                paths.push((d.join("projects/myprojects"), 2, ""));
                paths.push((d.join("projects/defaultprojects"), 1, ""))
            }
            // Steam shares the download directory between accounts. Never enumerate it.
            let workshop = r.join("steamapps/workshop/content/431960");
            if !subscriptions.is_empty() && safe_tree(&workshop) && workshop.is_dir() {
                for id in subscriptions.iter().take(4096) {
                    paths.push((workshop.join(id), 0, id.as_str()));
                }
            }
        }
        let folders = self.inner.lock().unwrap().folders.clone();
        for p in folders {
            paths.push((p, 2, ""))
        }
        let mut found = Vec::new();
        let mut seen = HashSet::new();
        let mut budget = 8192;
        for (p, d, w) in paths {
            collect(&p, d, &mut found, &mut seen, w, &mut budget)
        }
        found.sort_by_key(|i| {
            (
                ["video", "scene", "web", "application"]
                    .iter()
                    .position(|k| k == &i.kind)
                    .unwrap_or(4),
                i.title.to_lowercase(),
            )
        });
        let items=found.iter().map(|i|json!({"id":i.id,"title":i.title,"type":i.kind,"projectPath":display(&i.dir.join("project.json")),"workshopid":i.workshop})).collect::<Vec<_>>();
        let mut s = self.inner.lock().unwrap();
        let removed = |id: &str| {
            s.items.iter().any(|i| i.id == id && !i.workshop.is_empty())
                && !found.iter().any(|i| i.id == id)
        };
        if s.clip.as_ref().is_some_and(|c| removed(&c.id))
            || s.page.as_ref().is_some_and(|p| removed(&p.id))
        {
            s.clip = None;
            s.page = None;
        }
        s.items = found;

        json!({"install":install,"items":items})
    }
    fn apply(&self, id: &str) -> std::result::Result<(), String> {
        let mut s = self.inner.lock().unwrap();
        let i = s
            .items
            .iter()
            .find(|i| i.id == id)
            .ok_or("找不到选中的壁纸")?;
        if i.kind != "video" {
            match i.kind.as_str() {
                "web" => { resources::contained(&i.dir,"index.html")?; }
                "scene" => { resources::contained(&i.dir,"scene.pkg").or_else(|_|resources::contained(&i.dir,&i.file))?; resources::contained(&self.runtime.canonicalize().map_err(|_|"WebWallGL运行库缺失")?,"index.html")?; }
                "application" => {
                    let preview=resources::contained(&i.dir,&i.preview).map_err(|_|"应用壁纸缺少预览图片")?;
                    if !matches!(preview.extension().and_then(|x|x.to_str()).map(str::to_lowercase).as_deref(),Some("png"|"jpg"|"jpeg"|"webp"|"gif"|"bmp")){return Err("应用壁纸预览格式不支持".into())}
                }
                _=>return Err("未知壁纸类型".into())
            }
            let resource=Arc::new(Resources{id:i.id.clone(),root:i.dir.clone(),runtime:self.runtime.canonicalize().unwrap_or_else(|_|self.runtime.clone()),preview:i.preview.clone(),properties:Mutex::new(json!({"ok":true,"id":i.id,"props":[],"overrides":{}}))});
            s.page=Some(Page{id:i.id.clone(),title:i.title.clone(),kind:i.kind.clone(),paused:false,interactive:false,layout:Default::default(),resources:resource});
            s.clip=None;
            return Ok(())
        }
        let relative = Path::new(&i.file);
        if !relative
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
        {
            return Err("壁纸文件必须位于该项目内".into());
        }
        let p = i.dir.join(relative);
        if !safe_tree(&p) || !p.canonicalize().is_ok_and(|x| x.starts_with(&i.dir)) {
            return Err("壁纸视频不存在或不在项目内".into());
        }
        if !matches!(
            p.extension()
                .and_then(|v| v.to_str())
                .map(str::to_lowercase)
                .as_deref(),
            Some("mp4" | "webm" | "ogg")
        ) {
            return Err("该视频格式不能直接在应用内播放".into());
        }
        if s.clip.as_ref().is_some_and(|current|current.id==id) {s.clip.as_mut().unwrap().paused=false;return Ok(())}
        let f = File::open(&p).map_err(|_| "壁纸视频无法读取")?;
        s.clip = Some(Clip {
            id: i.id.clone(),
            title: i.title.clone(),
            file: Arc::new(f),
            paused: false,layout:Default::default(),
        });
        s.page=None;
        Ok(())
    }
    pub fn clip(&self) -> Option<Clip> {
        self.inner.lock().unwrap().clip.clone()
    }
    pub fn page(&self)->Option<Page>{self.inner.lock().unwrap().page.clone()}
    pub fn install(&self, c: &Ctx<'_>) -> Result<()> {
        let a = self.clone();
        let b = self.clone();
        let d = self.clone();
        let init = (|| -> rquickjs::Result<()> {
            let state=self.inner.clone();
            c.globals().set("__we_layout",Function::new(c.clone(),move|raw:String|{if let Ok(v)=serde_json::from_str::<VideoLayout>(&raw){let mut s=state.lock().unwrap();if let Some(clip)=&mut s.clip{clip.layout=v.clone();}if let Some(page)=&mut s.page{page.layout=v;}}})?)?;
            let project=self.inner.clone();
            c.globals().set("__we_project",Function::new(c.clone(),move|id:String|{let s=project.lock().unwrap();s.items.iter().find(|i|i.id==id).map(|i|resources::metadata(&i.dir)).unwrap_or(Value::Null).to_string()})?)?;
            let props=self.inner.clone();
            c.globals().set("__we_properties",Function::new(c.clone(),move|raw:String|{if let Ok(v)=serde_json::from_str::<Value>(&raw){if let Some(p)=&props.lock().unwrap().page{if v["id"]==p.id{*p.resources.properties.lock().unwrap()=v;}}}})?)?;
            c.globals().set(
                "__we_scan",
                Function::new(c.clone(), move || a.scan().to_string())?,
            )?;
            c.globals().set(
                "__we_apply",
                Function::new(c.clone(), move |id: String| {
                    b.apply(&id).err().unwrap_or_default()
                })?,
            )?;
            c.globals().set(
                "__we_control",
                Function::new(c.clone(), move |op: String| {
                    let mut s = d.inner.lock().unwrap();
                    if op == "stop" {
                        s.clip = None; s.page=None;
                    } else if let Some(clip) = s.clip.as_mut() {
                        clip.paused = op == "pause"
                    }
                    if let Some(page)=s.page.as_mut(){match op.as_str(){"pause"=>page.paused=true,"resume"=>page.paused=false,"interact"=>page.interactive=page.kind=="web"&&!page.interactive,_=>{}}}
                })?,
            )?;
            Ok(())
        })();
        init.map_err(|e| PluginError::Runtime(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_catalogued_local_entries_can_publish_a_clip_and_grants_survive_restart() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("projects");
        let data = t.path().join("state");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let outside = t.path().join("not-in-project.mp4");
        std::fs::write(&outside, b"outside").unwrap();
        for (name, kind, entry) in [
            ("good", "video", "film.mp4"),
            ("bad", "video", "../../not-in-project.mp4"),
            ("web", "web", "page.html"),
        ] {
            let d = root.join(name);
            std::fs::create_dir(&d).unwrap();
            std::fs::write(
                d.join("project.json"),
                json!({"title":name,"type":kind,"file":entry}).to_string(),
            )
            .unwrap();
        }
        std::fs::write(root.join("good/film.mp4"), b"bounded fixture media").unwrap();
        let c = Catalog::new(true, &data);
        assert_eq!(c.scan()["items"].as_array().unwrap().len(), 0);
        let root = display(&root);
        c.authorize(&root).unwrap();
        assert!(c.authorize(r"\\example.invalid\share").is_err());
        assert!(c.authorize("relative").is_err());
        let c = Catalog::new(true, &data);
        let list = c.scan();
        let items = list["items"].as_array().unwrap();
        assert_eq!(items.len(), 3);
        let id = |name: &str| {
            items.iter().find(|v| v["title"] == name).unwrap()["id"]
                .as_str()
                .unwrap()
        };
        assert!(c.apply("absent").is_err());
        assert!(c.apply(id("web")).is_err());
        std::fs::write(Path::new(&root).join("web/index.html"),"<canvas></canvas>").unwrap();
        c.apply(id("web")).unwrap();assert!(c.page().is_some());assert!(c.clip().is_none());
        assert!(c.apply(id("bad")).unwrap_err().contains("项目内"));
        assert!(c.clip().is_none());
        c.apply(id("good")).unwrap();
        assert!(c.page().is_none());
        let mut f = c.clip().unwrap().file.try_clone().unwrap();
        let mut bytes = vec![];
        f.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"bounded fixture media");
    }
}

#[cfg(test)]
mod appearance_tests {
 use super::*;
 use crate::{proxy::ProxyAwareHttpClient,ncm::gateway::{PureRustNcmGateway,NcmGatewayConfig},runtime::manager::{PluginManager,PluginManagerConfig}};
 #[tokio::test]
 async fn fixed_archive_shares_state_between_both_panels_and_updates_layout_without_reopening_media(){
 let t=tempfile::tempdir().unwrap();let folder=t.path().join("sample");std::fs::create_dir(&folder).unwrap();
 std::fs::write(folder.join("project.json"),r#"{"title":"光谱","type":"video","file":"clip.mp4"}"#).unwrap();std::fs::write(folder.join("clip.mp4"),b"metadata-only sample").unwrap();
 let archive=t.path().join("original.tep");std::fs::write(&archive,include_bytes!("../../tests/fixtures/wallpaper-engine-2.1.0/provider.tep")).unwrap();
 let http=ProxyAwareHttpClient::new(Default::default()).unwrap().with_offline_bili();
 let manager=PluginManager::new(PluginManagerConfig{plugins_dir:t.path().join("installed"),bundled_plugins_dir:None,data_root:t.path().join("data"),state_file:t.path().join("installed.json"),host_version:"2.0.3".into(),allow_loopback_http:false,idle_hibernate_ms:300000,official_ncm_login_available:false},http.clone(),PureRustNcmGateway::new(http, NcmGatewayConfig::default()),None);
 manager.install_tep_package(&archive,true).await.unwrap();manager.invoke_command(ID,"we.settings.save",&[json!({"action":"refresh","extraDir":display(&folder)})]).await.unwrap();
 let form=manager.invoke_command(ID,"we.appearance.open",&[]).await.unwrap();
 let field=|form:&Value,key:&str|form["fields"].as_array().unwrap().iter().find(|f|f["key"]==key).unwrap()["value"].clone();
 let id=field(&form,"wallpaper");assert!(id.as_str().is_some_and(|s|s.len()==16));
 manager.invoke_command(ID,"we.appearance.apply",&[json!({"wallpaper":id,"fit":"fill","quality":"1080","scrim":"35"})]).await.unwrap();
 let prev=manager.wallpaper_snapshot().flatten().unwrap();assert_eq!(prev.layout.fit,"fill");assert_eq!(prev.layout.scrim,35.);
 manager.invoke_command(ID,"we.appearance.layout",&[json!({"offsetX":"25","offsetY":"-20","offsetZ":"150","zoom":"125","fit":"cover"})]).await.unwrap();
 let next=manager.wallpaper_snapshot().flatten().unwrap();assert!(Arc::ptr_eq(&prev.file,&next.file));assert_eq!((next.layout.offset_x,next.layout.offset_y,next.layout.offset_z,next.layout.zoom),(25.,-20.,150.,125.));assert_eq!(next.layout.fit,"fill");
 assert!(next.layout.mini_cover);assert!(next.layout.playback_bg);
 manager.invoke_command(ID,"we.appearance.coverage",&[json!({"miniCover":false,"playbackBg":false})]).await.unwrap();
 let hidden=manager.wallpaper_snapshot().flatten().unwrap();assert!(!hidden.layout.mini_cover);assert!(!hidden.layout.playback_bg);
 let saved_cov=manager.settings_repository().get(ID,"state").unwrap().unwrap();assert_eq!(saved_cov["miniCover"],false);assert_eq!(saved_cov["playbackBg"],false);
 manager.invoke_command(ID,"we.appearance.coverage",&[json!({"miniCover":true,"playbackBg":true})]).await.unwrap();
 let restored=manager.wallpaper_snapshot().flatten().unwrap();assert!(restored.layout.mini_cover);assert!(restored.layout.playback_bg);
 let saved=manager.settings_repository().get(ID,"state").unwrap().unwrap();assert_eq!(saved["zoom"],"125");
 let sys=manager.invoke_command(ID,"we.settings",&[]).await.unwrap();assert_eq!(field(&sys,"wallpaper"),id);
 manager.shutdown_all().await;
 }

 #[tokio::test]
 async fn web_and_scene_pages_propagate_coverage_and_expected_urls(){
 let t=tempfile::tempdir().unwrap();
 let web_dir=t.path().join("wallpapers/web_sample");
 let scene_dir=t.path().join("wallpapers/scene_sample");
 std::fs::create_dir_all(&web_dir).unwrap();
 std::fs::create_dir_all(&scene_dir).unwrap();
 std::fs::write(web_dir.join("project.json"),r#"{"title":"网页演示","type":"web","file":"index.html"}"#).unwrap();
 std::fs::write(web_dir.join("index.html"),"<!doctype html><head></head><body>web</body>").unwrap();
 std::fs::write(scene_dir.join("project.json"),r#"{"title":"场景演示","type":"scene","file":"scene.json"}"#).unwrap();
 std::fs::write(scene_dir.join("scene.pkg"),b"PKG0001").unwrap();

 let archive=t.path().join("original.tep");
 std::fs::write(&archive,include_bytes!("../../tests/fixtures/wallpaper-engine-2.1.0/provider.tep")).unwrap();
 let http=ProxyAwareHttpClient::new(Default::default()).unwrap().with_offline_bili();
 let manager=PluginManager::new(PluginManagerConfig{plugins_dir:t.path().join("installed"),bundled_plugins_dir:None,data_root:t.path().join("data"),state_file:t.path().join("installed.json"),host_version:"2.0.3".into(),allow_loopback_http:false,idle_hibernate_ms:300000,official_ncm_login_available:false},http.clone(),PureRustNcmGateway::new(http, NcmGatewayConfig::default()),None);
 let manifest=manager.install_tep_package(&archive,true).await.unwrap();
 let runtime_dir=t.path().join("installed").join(&manifest.id).join(&manifest.version).join("lib/webwallgl");
 std::fs::create_dir_all(&runtime_dir).unwrap();
 std::fs::write(runtime_dir.join("index.html"),"<!doctype html><html><body>scene</body></html>").unwrap();

 let parent_root=t.path().join("wallpapers");
 manager.invoke_command(ID,"we.settings.save",&[json!({"action":"refresh","extraDir":display(&parent_root)})]).await.unwrap();
 let form=manager.invoke_command(ID,"we.appearance.open",&[]).await.unwrap();
 let options=form["fields"].as_array().unwrap().iter().find(|f|f["key"]=="wallpaper").unwrap()["options"].as_array().unwrap().clone();
 let find_id=|title:&str|options.iter().find(|o|o["label"]==title).unwrap()["value"].as_str().unwrap().to_string();
 let web_id=find_id("网页演示");
 let scene_id=find_id("场景演示");

 manager.invoke_command(ID,"we.appearance.apply",&[json!({"wallpaper":web_id,"fit":"cover","quality":"1080","scrim":"20"})]).await.unwrap();
 assert!(manager.wallpaper_snapshot().flatten().is_none());
 let web_page=manager.wallpaper_page_snapshot().flatten().unwrap();
 assert_eq!(web_page.kind,"web");
 assert_eq!(web_page.url(),format!("{ORIGIN}/web/{web_id}/index.html"));
 assert!(web_page.layout.mini_cover);
 assert!(web_page.layout.playback_bg);
 manager.invoke_command(ID,"we.appearance.coverage",&[json!({"miniCover":false,"playbackBg":true})]).await.unwrap();
 let web_cov=manager.wallpaper_page_snapshot().flatten().unwrap();
 assert!(!web_cov.layout.mini_cover);
 assert!(web_cov.layout.playback_bg);

 manager.invoke_command(ID,"we.appearance.apply",&[json!({"wallpaper":scene_id,"fit":"fill","quality":"original","scrim":"0"})]).await.unwrap();
 let scene_page=manager.wallpaper_page_snapshot().flatten().unwrap();
 assert_eq!(scene_page.kind,"scene");
 assert_eq!(scene_page.url(),format!("{ORIGIN}/scene-live/index.html?type=scene&src={scene_id}&mediaBase=%2Fscene-files&fit=stretch&sceneFps=60&muted=true&renderDpr=1"));
 manager.invoke_command(ID,"we.appearance.coverage",&[json!({"miniCover":true,"playbackBg":false})]).await.unwrap();
 let scene_cov=manager.wallpaper_page_snapshot().flatten().unwrap();
 assert!(scene_cov.layout.mini_cover);
 assert!(!scene_cov.layout.playback_bg);
 manager.shutdown_all().await;
 }
}
