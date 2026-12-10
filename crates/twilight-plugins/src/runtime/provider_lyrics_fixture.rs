use super::super::official_transport::Provider;
use serde_json::{json,Value};
use url::Url;

/// Newly authored lyrics for the disposable recordings, as returned by the fixed packages' APIs.
pub(super) fn read(provider:Provider,url:&Url,body:Option<&[u8]>)->Option<Value> {
    match (provider,url.host_str()?,url.path()) {
        (Provider::QqMusic,"c.y.qq.com","/lyric/fcgi-bin/fcg_query_lyric_new.fcg") if url.query_pairs().any(|(k,v)|k=="songmid"&&v=="TESTQQMID") =>
            Some(json!({"code":0,"lyric":"[00:00.00]檐下有人等雨停\n[00:00.50]一盏灯留在窗里","trans":"[00:00.00]Waiting for the rain\n[00:00.50]One window stays lit"})),
        (Provider::YoutubeMusic,"music.youtube.com","/youtubei/v1/next") if serde_json::from_slice::<Value>(body?).ok()?["videoId"]=="offline1234" =>
            Some(json!({"contents":{"singleColumnMusicWatchNextResultsRenderer":{"tabbedRenderer":{"watchNextTabbedResultsRenderer":{"tabs":[{
                "tabRenderer":{"endpoint":{"browseEndpoint":{"browseId":"LY-fixture-only","browseEndpointContextSupportedConfigs":{"browseEndpointContextMusicConfig":{"pageType":"MUSIC_PAGE_TYPE_TRACK_LYRICS"}}}}}
            }]}}}}})),
        (Provider::YoutubeMusic,"music.youtube.com","/youtubei/v1/browse") if serde_json::from_slice::<Value>(body?).ok()?["browseId"]=="LY-fixture-only" =>
            Some(json!({"sectionListRenderer":{"contents":[{"musicDescriptionShelfRenderer":{"description":{"runs":[{"text":"潮汐写在沙面\n夜色落在船沿"}]}}}]}})),
        _=>None,
    }
}
