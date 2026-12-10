export async function activate(ctx){
 const profile={nickname:'Harbor Listener',userId:81023,signature:'听潮，也听旧唱片。',follows:12,followeds:34}
 const session=loggedIn=>({loggedIn,profile:loggedIn?profile:null})
 for(const [ix,id,name] of [[0,'harbor-form','Harbor Server'],[1,'harbor-saved','Meridian Radio'],[2,'harbor-extra','Moonrise']]){
  let signed=ix===1
  await ctx.twilight.providers.register({id,name,capabilities:['login'],ui:{icon:ix===0?'pi pi-server':'pi pi-compass',color:'#428679',description:ix===0?'连接你的音乐服务器':'本地测试平台',authType:'settings'},
   async checkLogin(){return session(signed)},
   async loginWithServer(url,user,pw){signed=url==='https://music.example.test/jellyfin'&&user==='listener'&&pw==='demo-only';return session(signed)},
   async logout(){signed=false;return true}
  })
 }
}
