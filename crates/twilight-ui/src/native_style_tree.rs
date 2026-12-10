//! A complete observed semantic tree settles relational selectors before presentation.
use super::*;

#[derive(Default)]
pub(super) struct SemanticTrees(HashMap<WindowId,WindowTrees>);
impl Global for SemanticTrees {}
#[derive(Default)]
pub(super) struct WindowTrees {pass:u64,ordinals:HashMap<String,usize>,documents:HashMap<String,Document>}
struct Document {
    sheet:Arc<NativeStylesheet>,pass:u64,
    complete:Arc<ElementTree>,paths:HashMap<String,usize>,
    building:ElementTree,building_paths:HashMap<String,usize>,
}
impl Document {
    fn new(parent:&StyleContext,pass:u64)->Self {
        let mut base=ElementTree::default();
        for (index,node) in parent.tree.nodes.iter().take(2).enumerate() {base.push(node.clone(),(index>0).then_some(0));}
        Self{sheet:parent.sheet.clone(),pass,complete:Arc::new(base.clone()),paths:HashMap::new(),building:base,building_paths:HashMap::new()}
    }
}
pub(super) fn register(parent:&StyleContext,mut element:Element,native_id:Option<ElementId>,window:&Window,cx:&mut App)->StyleContext {
    let pass=window.layout_pass();
    let cache=cx.default_global::<SemanticTrees>().0.entry(window.window_handle().window_id()).or_default();
    if cache.pass!=pass {cache.pass=pass;cache.ordinals.clear();cache.documents.retain(|_,d|d.pass.saturating_add(8)>=pass);}
    let key=format!("{}/{}:{}#{}.{}:{native_id:?}",parent.layout_path,window.current_element_path(),element.tag,element.id,element.classes.join("."));
    let ordinal=cache.ordinals.entry(key.clone()).or_default();let path=format!("{key}[{ordinal}]");*ordinal+=1;
    let root=parent.semantic_document.is_none();
    let document_id=parent.semantic_document.clone().unwrap_or_else(||path.clone());
    let document=cache.documents.entry(document_id.clone()).or_insert_with(||Document::new(parent,pass));
    if !Arc::ptr_eq(&document.sheet,&parent.sheet)&&*document.sheet!=*parent.sheet {*document=Document::new(parent,pass);}
    if document.pass!=pass {
        document.pass=pass;document.building=ElementTree{nodes:parent.tree.nodes[..2].to_vec()};document.building_paths.clear();
    }
    if let Some(&index)=document.paths.get(&path) {element.content_size=document.complete.nodes[index].content_size;}
    let build_parent=document.building_paths.get(&parent.layout_path).copied().unwrap_or(1);
    let index=document.building.push(element.clone(),Some(build_parent));document.building_paths.insert(path.clone(),index);
    let mut tree=document.complete.clone();
    let node=if let Some(&index)=document.paths.get(&path) {
        if !tree.semantic_matches(index,element.clone()) {Arc::make_mut(&mut tree).replace_semantic(index,element);}index
    }else{
        let parent=document.paths.get(&parent.layout_path).copied().unwrap_or(1);
        Arc::make_mut(&mut tree).push(element,Some(parent))
    };
    let mut child=parent.clone();child.tree=tree;child.parent=node;child.layout_path=path;
    child.semantic_document=Some(document_id);child.semantic_root=root;child.computed.get_mut().clear();child
}
pub(super) fn finish(context:&StyleContext,window:&mut Window,cx:&mut App) {
    if !context.semantic_root {return;}
    let Some(id)=&context.semantic_document else{return};
    let cache=cx.default_global::<SemanticTrees>();
    let Some(document)=cache.0.get_mut(&window.window_handle().window_id()).and_then(|c|c.documents.get_mut(id))else{return};
    document.building.index_observed_tree();
    if document.complete.as_ref()!=&document.building || document.paths!=document.building_paths {
        document.complete=Arc::new(document.building.clone());document.paths=document.building_paths.clone();window.request_layout_retry();
    }
}
pub(super) fn measure(context:&StyleContext,size:ContainerSize,window:&Window,cx:&mut App) {
    let Some(id)=&context.semantic_document else{return};
    if let Some(document)=cx.default_global::<SemanticTrees>().0.get_mut(&window.window_handle().window_id()).and_then(|c|c.documents.get_mut(id))
        && let Some(&node)=document.building_paths.get(&context.layout_path) {document.building.nodes[node].content_size=Some(size);}
}
pub(super) fn take(window:WindowId,cx:&mut App)->Option<WindowTrees> {cx.default_global::<SemanticTrees>().0.remove(&window)}
pub(super) fn restore(window:WindowId,old:Option<WindowTrees>,cx:&mut App) {let cache=cx.default_global::<SemanticTrees>();cache.0.remove(&window);if let Some(old)=old{cache.0.insert(window,old);}}
