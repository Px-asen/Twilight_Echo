/*
KuGouMusicApi routes from commit 2e2bcba4bf81c0833b44aad566c9a7edaba9c8cd.
https://github.com/MakcRe/KuGouMusicApi
Adapted for the native Twilight Echo sandbox: explicit dependencies replace CommonJS.
MIT License

Copyright (c) 2023 MakcRe

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to
deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or
sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS
IN THE SOFTWARE.
*/
export function createKugouRoutes({
  randomString,
  playlistAesEncrypt,
  playlistAesDecrypt,
  rsaEncrypt2,
  cryptoRSAEncrypt,
  signParamsKey,
  decodeLyrics
}) {
  const appid = 3116,
    clientver = 11440,
    srcappid = 2919
  const process = { env: { platform: 'lite' } }
  const routes = {}

  // Upstream module/song_url.js
  // 获取音乐urls
  // quality 支持 魔法音乐
  // piano 钢琴
  // acappella 人声 伴奏 分离
  // subwoofer 乐器
  // ancient 尤克里里
  // dj dj
  routes['/song/url'] = (params, useAxios) => {
    const quality = ['piano', 'acappella', 'subwoofer', 'ancient', 'dj', 'surnay'].includes(
      params.quality
    )
      ? `magic_${params?.quality}`
      : params.quality

    const isLite = process.env.platform === 'lite'
    const page_id = isLite ? 967177915 : 151369488
    const ppage_id = isLite
      ? params.ppage_id || '356753938,823673182,967485191'
      : '463467626,350369493,788954147'

    const dataMap = {
      album_id: Number(params.album_id ?? 0),
      area_code: 1,
      hash: (params?.hash || '').toLowerCase(),
      ssa_flag: 'is_fromtrack',
      version: 11430,
      page_id,
      quality: quality || 128,
      album_audio_id: Number(params.album_audio_id ?? 0),

      behavior: 'play',
      pid: isLite ? 411 : 2,
      cmd: 26,
      pidversion: 3001,
      IsFreePart: params?.free_part ? 1 : 0, //是否返回试听部分（仅部分歌曲）
      ppage_id,
      cdnBackup: 1,
      module: '',
      clientver: 11430
    }

    return useAxios({
      url: '/v5/url',
      method: 'GET',
      params: dataMap,
      encryptType: 'android',
      headers: { 'x-router': 'trackercdn.kugou.com' },
      encryptKey: true,
      notSign: true,
      cookie: Object.assign({}, { dfid: randomString(24) }, params?.cookie)
    })
  }

  // Upstream module/register_dev.js
  routes['/register/dev'] = (params, useAxios) => {
    const userid = params?.userid || params?.cookie?.userid || 0
    const token = params?.token || params.cookie?.token || ''
    //可用内存，单位是字节
    const availableRamSize = params?.availableRamSize || 4983533568
    //内部存储可用空间，单位是字节（约 48 MB）
    const availableRomSize = params?.availableRomSize || 48114719
    //外部存储可用空间，单位是字节（约 48 MB）
    const availableSDSize = params?.availableSDSize || 48114717
    //基带版本
    const basebandVer = params?.basebandVer || ''
    //电池电量百分比
    const batteryLevel = params?.batteryLevel || 100
    //电池状态
    const batteryStatus = params?.batteryStatus || 3
    //品牌
    const brand = params?.brand || 'Redmi'
    //设备序号
    const buildSerial = params?.buildSerial || 'unknown'
    //设备代号
    const device = params?.device || 'marble'
    //IMEI 号
    const imei = params?.imei || params.cookie?.KUGOU_API_GUID
    //sim 卡号序号
    const imsi = params?.imsi || ''
    //厂商
    const manufacturer = params?.manufacturer || 'Xiaomi'
    //设备uuid
    const uuid = params?.uuid || params.cookie?.KUGOU_API_GUID
    //是否有加速度传感器
    const accelerometer = params?.accelerometer || false
    //加速度传感器值
    const accelerometerValue = params?.accelerometerValue || ''
    //是否有重力传感器
    const gravity = params?.gravity || false
    //重力传感器的值
    const gravityValue = params?.gravityValue || ''
    //是否有陀螺仪
    const gyroscope = params?.gyroscope || false
    //陀螺仪的值
    const gyroscopeValue = params?.gyroscopeValue || ''
    //是否有光线传感器
    const light = params?.light || false
    //光线传感器的值
    const lightValue = params?.lightValue || ''
    //是否有磁力传感器
    const magnetic = params?.magnetic || false
    //磁力传感器的值
    const magneticValue = params?.magneticValue || ''
    //是否有方向传感器
    const orientation = params?.orientation || false
    //方向传感器的值
    const orientationValue = params?.orientationValue || ''
    //是否有压力传感器
    const pressure = params?.pressure || false
    //压力传感器的值
    const pressureValue = params?.pressureValue || ''
    //是否有步数传感器
    const step_counter = params?.step_counter || false
    //步数传感器的值
    const step_counterValue = params?.step_counterValue || ''
    //是否有温度传感器
    const temperature = params?.temperature || false
    //温度传感器的值
    const temperatureValue = params?.temperatureValue || ''

    const dataMap = {
      availableRamSize: availableRamSize,
      availableRomSize: availableRomSize,
      availableSDSize: availableSDSize,
      basebandVer: basebandVer,
      batteryLevel: batteryLevel,
      batteryStatus: batteryStatus,
      brand: brand,
      buildSerial: buildSerial,
      device: device,
      imei: imei,
      imsi: imsi,
      manufacturer: manufacturer,
      uuid: uuid,
      accelerometer: accelerometer,
      accelerometerValue: accelerometerValue,
      gravity: gravity,
      gravityValue: gravityValue,
      gyroscope: gyroscope,
      gyroscopeValue: gyroscopeValue,
      light: light,
      lightValue: lightValue,
      magnetic: magnetic,
      magneticValue: magneticValue,
      orientation: orientation,
      orientationValue: orientationValue,
      pressure: pressure,
      pressureValue: pressureValue,
      step_counter: step_counter,
      step_counterValue: step_counterValue,
      temperature: temperature,
      temperatureValue: temperatureValue
    }

    const aesEncrypt = playlistAesEncrypt(dataMap)

    const p = rsaEncrypt2({ aes: aesEncrypt.key, uid: userid, token })

    return new Promise((resolve, reject) => {
      useAxios({
        baseURL: 'https://userservice.kugou.com',
        url: '/risk/v2/r_register_dev',
        method: 'POST',
        data: aesEncrypt.str,
        params: { part: 1, platid: 1, p },
        encryptType: 'android',
        cookie: params?.cookie || {},
        responseType: 'arraybuffer'
      })
        .then((res) => {
          res.body = playlistAesDecrypt({ str: res.body.toString('base64'), key: aesEncrypt.key })

          const { body } = res
          if (body?.status === 1 && body?.data) {
            res.cookie.push(`dfid=${res.body.data['dfid']}`)
          }

          resolve(res)
        })
        .catch((e) => reject(e))
    })
  }

  // Upstream module/login_qr_key.js
  // 二维码 key 生成接口
  routes['/login/qr/key'] = (params, useAxios) => {
    return useAxios({
      baseURL: 'https://login-user.kugou.com',
      url: '/v2/qrcode',
      method: 'GET',
      params: {
        appid: params?.type === 'web' ? 1014 : 1001,
        type: 1,
        plat: 4,
        qrcode_txt: `https://h5.kugou.com/apps/loginQRCode/html/index.html?appid=${appid}&`,
        srcappid
      },
      encryptType: 'web',
      cookie: params?.cookie || {}
    })
  }

  // Upstream module/login_qr_check.js
  // 酷狗二维码状态检测
  // 0 为二维码过期，1 为等待扫码，2 为待确认，4 为授权登录成功（4 状态码下会返回 token）
  routes['/login/qr/check'] = (params, useAxios) => {
    return new Promise((resolve, reject) => {
      useAxios({
        baseURL: 'https://login-user.kugou.com',
        url: '/v2/get_userinfo_qrcode',
        method: 'GET',
        params: {
          plat: 4,
          appid,
          srcappid,
          qrcode: params?.key,
          dev: params?.cookie?.KUGOU_API_DEV
        },
        encryptType: 'web',
        cookie: params?.cookie || {}
      })
        .then((resp) => {
          if (resp.body?.data?.status == 4) {
            resp.cookie.push(`token=${resp.body?.data?.token}`)
            resp.cookie.push(`userid=${resp.body?.data?.userid}`)
          }
          resolve(resp)
        })
        .catch((e) => reject(e))
    })
  }

  // Upstream module/user_detail.js
  routes['/user/detail'] = (params, useAxios) => {
    const token = params?.token || params?.cookie?.token || ''
    const userid = Number(params?.userid || params?.cookie?.userid || '0')
    const clienttime_ms = Math.floor(Date.now() / 1000)
    const pk = cryptoRSAEncrypt({ token, clienttime: clienttime_ms }).toUpperCase()

    const dataMap = {
      visit_time: clienttime_ms,
      usertype: 1,
      p: pk,
      userid
    }

    return useAxios({
      url: '/v3/get_my_info',
      method: 'POST',
      data: dataMap,
      params: { plat: 1 },
      encryptType: 'android',
      cookie: params?.cookie || {},
      headers: { 'x-router': 'usercenter.kugou.com' }
    })
  }

  // Upstream module/user_playlist.js
  // 获取用户歌单

  routes['/user/playlist'] = (params, useAxios) => {
    const userid = params?.cookie?.userid || params?.userid || 0
    const token = params?.cookie?.token || params?.token || ''

    const dataMap = {
      userid,
      token,
      total_ver: 979,
      type: 2,
      page: params?.page || 1,
      pagesize: params?.pagesize || 30
    }

    return useAxios({
      url: '/v7/get_all_list',
      encryptType: 'android',
      method: 'post',
      data: dataMap,
      params: { plat: 1, userid: Number(userid), token },
      cookie: params?.cookie,
      headers: { 'x-router': 'cloudlist.service.kugou.com' }
    })
  }

  // Upstream module/playlist_track_all.js
  // 获取歌单所有歌曲
  routes['/playlist/track/all'] = (params, useAxios) => {
    const pagesize = params?.pagesize || 30
    const paramsMap = {
      area_code: 1,
      begin_idx: (Number(params.page || 1) - 1) * pagesize,
      plat: 1,
      type: 1,
      // module: 'NONE',
      mode: 1,
      personal_switch: 1,
      extend_fields: 'abtags,hot_cmt,popularization',
      // page: params?.page || 1,
      pagesize,
      global_collection_id: params?.id
    }

    return useAxios({
      url: '/pubsongs/v2/get_other_list_file_nofilt',
      method: 'GET',
      encryptType: 'android',
      params: paramsMap,
      cookie: params?.cookie || {}
      // headers: { 'x-router': 'pubsongscdn.kugou.com' },
    })
  }

  // Upstream module/top_playlist.js
  // 歌单
  // categoryid 0：推荐，11292：HI-RES

  routes['/top/playlist'] = (params, useAxios) => {
    const dateTime = (Date.now() / 1000).toFixed(0)
    const specialRecommend = {
      withtag: params?.withtag || 1,
      withsong: params?.withsong || 1,
      sort: params?.sort || 1,
      ugc: 1,
      is_selected: 0,
      withrecommend: 1,
      area_code: 1,
      categoryid: params?.category_id || 0
    }

    const dataMap = {
      appid,
      mid: params?.cookie?.KUGOU_API_MID,
      clientver,
      platform: 'android',
      clienttime: dateTime,
      userid: params?.userid || params?.cookie?.userid || 0,
      module_id: params?.module_id || 1,
      page: params?.page || 1,
      pagesize: params?.pagesize || 30,
      key: signParamsKey(dateTime.toString()),
      special_recommend: specialRecommend,
      req_multi: 1,
      retrun_min: 5,
      return_special_falg: 1
    }

    return useAxios({
      url: '/v2/special_recommend',
      encryptType: 'android',
      method: 'POST',
      data: dataMap,
      cookie: params?.cookie || {},
      headers: { 'x-router': 'specialrec.service.kugou.com' }
    })
  }

  // Upstream module/everyday_recommend.js
  routes['/everyday/recommend'] = (params, useAxios) => {
    return useAxios({
      url: '/everyday_song_recommend',
      encryptType: 'android',
      method: 'POST',
      params: { platform: params.platform || 'ios' },
      cookie: params?.cookie || {},
      headers: { 'x-router': 'everydayrec.service.kugou.com' }
    })
  }

  // Upstream module/personal_fm.js
  routes['/personal/fm'] = (params, useAxios) => {
    const userid = params?.cookie?.userid || params?.userid || 0
    const token = params?.cookie?.token || params?.token || 0
    const vip_type = params?.cookie?.vip_type || params?.vipType || 0
    const dateTime = Date.now()

    const dataMap = {
      appid,
      clienttime: dateTime,
      mid: params?.cookie?.KUGOU_API_MID,
      action: params?.action || 'play',
      recommend_source_locked: 0,
      song_pool_id: Number(params?.song_pool_id || 0),
      callerid: 0,
      m_type: 1,
      platform: params?.platform || 'ios',
      area_code: 1,
      remain_songcnt: Number(params?.remain_songcnt || 0),
      clientver,
      is_overplay: params?.is_overplay ? 1 : 0,
      mode: params?.mode || 'normal',
      fakem: 'ca981cfc583a4c37f28d2d49000013c16a0a',
      key: signParamsKey(dateTime)
    }

    if (userid) {
      dataMap['userid'] = userid
      dataMap['kguid'] = userid
    }
    if (token) dataMap['token'] = token
    if (vip_type) dataMap['vip_type'] = vip_type

    if (params?.hash) dataMap['hash'] = params.hash
    if (params?.songid) dataMap['songid'] = params.songid
    if (params?.playtime) dataMap['playtime'] = params.playtime

    return useAxios({
      url: '/v2/personal_recommend',
      data: dataMap,
      method: 'post',
      encryptType: 'android',
      cookie: params?.cookie || {},
      headers: { 'x-router': 'persnfm.service.kugou.com' }
    })
  }

  // Upstream module/rank_audio.js
  // 获取排行榜音乐列表
  routes['/rank/audio'] = (params, useAxios) => {
    const dataMap = {
      show_portrait_mv: 1,
      show_type_total: 1,
      filter_original_remarks: 1,
      area_code: 1,
      pagesize: params.pagesize || 30,
      rank_cid: params.rank_cid || 0,
      type: 1,
      page: params.page || 1,
      rank_id: params.rankid
    }
    return useAxios({
      url: '/openapi/kmr/v2/rank/audio',
      method: 'post',
      data: dataMap,
      encryptType: 'android',
      cookie: params?.cookie || {},
      headers: { 'kg-tid': '369' }
    })
  }

  // Upstream module/artist_detail.js
  routes['/artist/detail'] = (params, useAxios) => {
    return useAxios({
      url: '/kmr/v3/author',
      method: 'POST',
      data: { author_id: params.id },
      encryptType: 'android',
      cookie: params?.cookie || {},
      headers: { 'x-router': 'openapi.kugou.com', 'kg-tid': '36' }
    })
  }

  // Upstream module/artist_audios_new.js
  routes['/artist/audios/new'] = (params, useAxios) => {
    return useAxios({
      url: '/openapi/kmr/v2/audio_group/author',
      method: 'GET',
      params: {
        author_id: params.id,
        area_code: 'all',
        sort: params?.sort === 'hot' ? 1 : 2,
        page: params?.page || 1,
        pagesize: params?.pagesize || 30,
        replace_api_version: 1,
        mvdata_need: 1,
        show_audio_honor: 1,
        show_audio_tag: 1,
        replace_need: 1
      },
      encryptType: 'android',
      cookie: params?.cookie || {},
      headers: { 'kg-tid': '36' }
    })
  }

  // Upstream module/artist_albums.js
  routes['/artist/albums'] = (params, useAxios) => {
    return useAxios({
      url: '/kmr/v1/author/albums',
      method: 'POST',
      data: {
        author_id: params.id,
        pagesize: params?.pagesize || 30,
        page: params?.page || 1,
        sort: params?.sort === 'hot' ? 3 : 1,
        category: 1,
        area_code: 'all'
      },
      encryptType: 'android',
      cookie: params?.cookie || {},
      headers: { 'x-router': 'openapi.kugou.com', 'kg-tid': '36' }
    })
  }

  // Upstream module/album_songs.js
  routes['/album/songs'] = (params, useAxios) => {
    return useAxios({
      url: '/v1/album_audio/lite',
      method: 'POST',
      data: {
        album_id: params.id,
        is_buy: params?.is_buy || '',
        page: params?.page || 1,
        pagesize: params?.pagesize || 30
      },
      encryptType: 'android',
      cookie: params?.cookie || {},
      headers: { 'x-router': 'openapi.kugou.com', 'kg-tid': '255' }
    })
  }

  // Upstream module/search_lyric.js
  // 歌词搜索
  routes['/search/lyric'] = (params, useAxios) => {
    const dataMap = {
      album_audio_id: params?.album_audio_id || 0,
      appid,
      clientver,
      duration: params.duration || 0,
      hash: params?.hash || '',
      keyword: params?.keywords || '',
      lrctxt: 1,
      man: params.man ?? 'no'
    }

    return useAxios({
      baseURL: 'https://lyrics.kugou.com',
      url: '/v1/search',
      method: 'GET',
      params: dataMap,
      cookie: params?.cookie || {},
      encryptType: 'android',
      clearDefaultParams: true,
      notSign: true
    })
  }

  // Upstream module/lyric.js
  // 歌词获取
  routes['/lyric'] = (params, useAxios) => {
    const dataMap = {
      ver: 1,
      client: params?.client || 'android',
      id: params?.id,
      accesskey: params?.accesskey,
      fmt: params.fmt || 'krc',
      charset: 'utf8'
    }

    return new Promise((resolve, reject) => {
      useAxios({
        baseURL: 'https://lyrics.kugou.com',
        url: '/download',
        method: 'GET',
        params: dataMap,
        cookie: params?.cookie || {},
        encryptType: 'android'
      })
        .then((res) => {
          if (params?.decode) {
            if (res.body?.content) {
              res.body['decodeContent'] =
                params?.fmt == 'lrc' || Number(res.body?.contenttype) !== 0
                  ? Buffer.from(res.body?.content, 'base64').toString()
                  : decodeLyrics(res.body.content)
              resolve(res)
              return
            }
          }
          resolve(res)
        })
        .catch((e) => reject(e))
    })
  }

  return routes
}
