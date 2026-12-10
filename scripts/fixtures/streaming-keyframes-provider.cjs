'use strict'
// Keep the same MIT catalog and covers; select the renderer's original, non-presentation home.
module.exports=function keyframesProvider(p){
 delete p.ui.streamingHome
 p.capabilities=[...new Set([...p.capabilities,'login'])]
 p.checkLogin=async()=>({loggedIn:true,profile:{id:'harbor',nickname:'北岸听众'}})
 p.fetchUserLibrary=async()=>({playlists:await p.fetchRecommendPlaylists(),profile:{id:'harbor',nickname:'北岸听众'}})
}
