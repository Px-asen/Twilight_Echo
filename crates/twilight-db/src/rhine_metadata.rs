//! Revisioned Rhine documents retain source identity, history and field provenance.
use crate::{DbError, DbResult, TwilightDb, metadata_work::{self,Command}};
use serde_json::{Value,json};

pub fn validate(value: &Value) -> DbResult<()> {
    if value["revision"].as_u64().is_none_or(|n| n > 9_007_199_254_740_991)
        || !value["value"].is_object()
        || serde_json::to_vec(&value["value"])?.len() > 16 * 1024 * 1024
        || value["value"].get("albums").is_some_and(|a|!a.is_object())
    {
        return Err(DbError::invalid_arg("Invalid metadata document"));
    }
    Ok(())
}
fn call(db:&TwilightDb,op:&str,id:&str,input:Value)->DbResult<Value>{
    metadata_work::execute(db,Command::RhineDocument,json!([op,id,input]))
}
pub fn read(db:&TwilightDb,id:&str)->DbResult<Option<Value>>{
    let value=call(db,"read",id,Value::Null)?;
    Ok((!value.is_null()).then_some(value))
}
pub fn open(db:&TwilightDb,id:&str,document:Value)->DbResult<Value>{
    validate(&document)?;
    call(db,"open",id,document)
}
pub fn edit(db:&TwilightDb,id:&str,document:Value,automatic:bool)->DbResult<Value>{
    validate(&document)?;
    call(db,if automatic{"automatic"}else{"edit"},id,document)
}
pub fn history(db:&TwilightDb,id:&str,offset:usize,limit:usize)->DbResult<Value>{
    call(db,"history",id,json!({"offset":offset,"limit":limit}))
}
pub fn restore(db:&TwilightDb,id:&str,revision:i64,expected:i64)->DbResult<Value>{
    call(db,"restore",id,json!({"revision":revision,"expectedRevision":expected}))
}
pub fn inspect(db:&TwilightDb,id:&str,operation:&str,args:Value)->DbResult<Value>{
    if !matches!(operation,"status"|"inventory"|"history"|"history.read"|"provenance.list"|"provenance.read"|"provenance.review") {
        return Err(DbError::invalid_arg("Unknown music metadata inspection"));
    }
    call(db,operation,id,args)
}
