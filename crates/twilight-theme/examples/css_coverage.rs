//! Inventory unmapped CSS against the original renderer, keeping each source location.
use std::{collections::BTreeMap,path::Path};
fn visit(path:&Path, result:&mut BTreeMap<String,Vec<String>>) -> Result<(),Box<dyn std::error::Error>> {
    if path.is_dir() {
        for item in std::fs::read_dir(path)? { visit(&item?.path(),result)?; }
        return Ok(());
    }
    let extension=path.extension().and_then(|v|v.to_str()).unwrap_or("");
    if !matches!(extension,"css"|"vue") {return Ok(());}
    let source=std::fs::read_to_string(path)?;
    let mut blocks=Vec::new();
    if extension=="css" {blocks.push(source.as_str());} else {
        let mut tail=source.as_str();
        while let Some(start)=tail.find("<style") {
            tail=&tail[start..];
            let Some(open)=tail.find('>') else{break};tail=&tail[open+1..];
            let Some(close)=tail.find("</style>") else{break};blocks.push(&tail[..close]);tail=&tail[close+8..];
        }
    }
    for block in blocks {
        match twilight_theme::native_style::NativeStylesheet::parse(block) {
            Ok(sheet)=>for item in sheet.unsupported {result.entry(item).or_default().push(path.display().to_string());},
            Err(error)=>{result.entry(format!("parse:{error}")).or_default().push(path.display().to_string());}
        }
    }
    Ok(())
}
fn main()->Result<(),Box<dyn std::error::Error>>{
    let source=std::env::args_os().nth(1).ok_or("expected renderer directory")?;
    let mut gaps=BTreeMap::new();visit(Path::new(&source),&mut gaps)?;
    for files in gaps.values_mut(){files.sort();files.dedup();}
    println!("{}",serde_json::to_string_pretty(&gaps)?);Ok(())
}
