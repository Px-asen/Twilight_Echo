// Declarative controls for the verified 2.1.0 catalog only. Actual selections and
// persistence belong to the same plugin session as the system settings panel.
export function registerWallpaperAppearance(api) {
  const cmd = (name) => 'we.appearance.' + name
  const opts = (pairs) => pairs.map(([value, label]) => ({ value, label }))
  const fits = opts([
    ['cover', '裁切铺满'],
    ['contain', '完整显示'],
    ['fill', '拉伸']
  ])
  const levels = opts([
    ['original', '原画'],
    ['1080', '1080P'],
    ['720', '720P']
  ])
  const scrims = opts([
    ['0', '不暗化'],
    ['20', '暗化 20%'],
    ['35', '暗化 35%'],
    ['50', '暗化 50%']
  ])
  function form(values = {}, message = '', refresh = false) {
    const s = api.state(),
      query = String(values.filter || '').slice(0, 120)
    const all = api.items(refresh),
      shown = api.filter(all, query).slice(0, 30)
    const current = shown.find((i) => i.id === (values.wallpaper || s.selected)) || shown[0]
    const select = (key, label, options, defaultValue) => ({
      key,
      type: 'select',
      label,
      options,
      value: String(values[key] ?? defaultValue)
    })
    const range = (key, label, min, max, step, initial, unit) => ({
      key,
      type: 'range',
      label,
      min,
      max,
      step,
      unit,
      value: String(values[key] ?? s[key] ?? initial)
    })
    return {
      kind: 'settings-form',
      submitCommand: cmd('apply'),
      notice: message || (s.selected ? (s.paused ? '已暂停' : '已应用') : '已关闭'),
      fields: [
        { key: 'filter', label: '筛选壁纸', type: 'text', placeholder: '筛选…', value: query },
        {
          key: 'wallpaper',
          type: 'select',
          label: '壁纸',
          options: shown.length
            ? shown.map((i) => ({ label: i.title, value: i.id }))
            : [{ value: '', label: '没有匹配的壁纸' }],
          value: current?.id || ''
        },
        select('quality', '画质', levels, s.quality),
        ...[['miniCover','使用当前壁纸覆盖迷你播放器背景'],['playbackBg','使用当前壁纸作为播放页背景']].map(([key,label])=>({key,label,type:'toggle',value:s[key]!==false,command:cmd('coverage')})),
        select('fit', '填充', fits, s.fit),
        select('scrim', '暗化', scrims, s.scrim),
        range('offsetX', 'X', -100, 100, 1, 0, ''),
        range('offsetY', 'Y', -100, 100, 1, 0, ''),
        range('offsetZ', 'Z', -1000, 1000, 10, 0, ''),
        range('zoom', '缩放', 50, 200, 5, 100, '%'),
        ...propertyFields(all.find(i=>i.id===s.selected)),
        ...(all.find(i=>i.id===s.selected)?.type==='web'?[{key:'interact',label:s.interactive?'退出交互':'交互',type:'button',command:cmd('interact')}]:[]),
        ...[
          ['pause', s.paused ? '继续' : '暂停'],
          ['stop', '关闭'],
          ['filtering', '筛选'],
          ['layout', '调整布局']
        ].map(([key, label]) => ({ key, label, type: 'button', command: cmd(key) }))
      ]
    }
  }
  function propertyFields(item) {
    const props=api.props(item).props, values=Object.fromEntries(props.map(p=>[p.name,p.value]));
    const fields=[];
    props.forEach((p,index)=>{
      if(!evalPropCondition(p.condition,values))return;
      const key='wep.'+index;
      const field={key,label:String(p.text||p.name).slice(0,120),section:'壁纸属性',command:cmd('properties')};
      if(p.ptype==='group'||p.ptype==='text') { fields.push({...field,key:'wet.'+index,type:'text',value:String(p.text||p.name)});return; }
      if(p.ptype==='bool')Object.assign(field,{type:'toggle',value:p.value===true});
      else if(p.ptype==='slider')Object.assign(field,{type:'range',min:p.min??0,max:p.max??100,step:p.step??(p.precision?10**-p.precision:1),value:Number(p.value)});
      else if(p.ptype==='color')Object.assign(field,{type:'color',value:toHex(p.value)});
      else if(p.ptype==='combo')Object.assign(field,{type:'select',value:JSON.stringify(p.value),options:(p.options||[]).filter(o=>evalPropCondition(o.condition,values)).map(o=>({label:String(o.label).slice(0,100),value:JSON.stringify(o.value)}))});
      else if(p.ptype==='file'||p.ptype==='directory'){
        const files=p.ptype==='directory'?[...new Set((p.files||[]).map(f=>f.includes('/')?f.slice(0,f.lastIndexOf('/')):''))]:p.files||[];
        Object.assign(field,{type:'select',value:String(p.value||''),options:[{label:'（未选择）',value:''},...files.map(f=>({label:f.slice(0,100),value:f}))]});
      } else Object.assign(field,{type:'text',value:String(p.value??'')});
      fields.push(field);
    });
    if(props.length)fields.push({key:'resetProperties',label:'恢复壁纸默认属性',type:'button',section:'壁纸属性',command:cmd('resetProperties')});
    return fields;
  }
  function toHex(value){
    if(/^#[a-f0-9]{6}$/i.test(value))return value;
    const c=String(value||'0 0 0').trim().split(/\s+/).slice(0,3).map(v=>Math.round(Math.max(0,Math.min(1,Number(v)||0))*255).toString(16).padStart(2,'0'));
    return '#'+c.join('');
  }
  api.register(cmd('coverage'),async values=>{const s=api.state();for(const k of ['miniCover','playbackBg'])if(k in values)s[k]=values[k]===true||values[k]==='true';api.update({},true);await api.persist();return {form:form({},'覆盖范围已保存')};});
  api.register(cmd('properties'),async values=>{
    const s=api.state(),item=api.items().find(i=>i.id===s.selected);
    const props=api.props(item).props;
    s.userProps=s.userProps||{};const overrides=s.userProps[s.selected]||{};
    props.forEach((p,index)=>{
      const raw=values['wep.'+index];if(raw==null||p.ptype==='group'||p.ptype==='text')return;
      let v=raw;
      if(p.ptype==='combo'){try{v=JSON.parse(raw)}catch{return}if(!(p.options||[]).some(o=>JSON.stringify(o.value)===JSON.stringify(v)))return;}
      else if(p.ptype==='bool')v=raw===true||raw==='true';
      else if(p.ptype==='slider'){v=Number(raw);if(!Number.isFinite(v))return;v=Math.max(p.min??0,Math.min(p.max??100,v));}
      else if(p.ptype==='color'){if(!/^#[a-f0-9]{6}$/i.test(raw)||raw.toLowerCase()===toHex(p.value).toLowerCase())return;v=[1,3,5].map(i=>String(parseInt(raw.slice(i,i+2),16)/255)).join(' ');}
      else if(p.ptype==='file'||p.ptype==='directory'){
        const allowed=p.ptype==='directory'?[...new Set((p.files||[]).map(f=>f.includes('/')?f.slice(0,f.lastIndexOf('/')):''))]:p.files||[];
        if(v!==''&&!allowed.includes(v))return;
      }
      // Sending a whole form must not turn untouched defaults into persistent overrides.
      if(JSON.stringify(v)!==JSON.stringify(p.value))overrides[p.name]=v;
    });
    if(Object.keys(overrides).length)s.userProps[s.selected]=overrides;
    api.publish(item);await api.persist();return {form:form(values,'属性已保存')};
  });
  api.register(cmd('resetProperties'),async()=>{const s=api.state();delete s.userProps?.[s.selected];api.publish();await api.persist();return {form:form({},'已恢复默认属性')};});
  api.register(cmd('interact'),async()=>{const s=api.state();const item=api.items().find(i=>i.id===s.selected);if(item?.type!=='web')throw new Error('仅网页壁纸支持交互');s.interactive=!s.interactive;api.control('interact');await api.persist();return {form:form({},s.interactive?'交互中 · 按右上角退出交互返回':'已退出交互')};});
  api.register(cmd('open'), () => form({}, '', true))
  api.register(cmd('filtering'), (values) => form(values, '', true))
  api.register(cmd('apply'), async (values) => {
    const item = api.items(true).find((i) => i.id === values.wallpaper)
    if (!item) throw new Error('壁纸不存在')
    api.update(values, false)
    await api.apply(item)
    return { message: '已应用', form: form({}, '已应用') }
  })
  api.register(cmd('layout'), async (values) => {
    const keys = ['offsetX', 'offsetY', 'offsetZ', 'zoom']
    const changed = keys.some((k) => Number(values[k]) !== Number(api.state()[k]))
    if (changed) {
      api.update(values, true)
      await api.persist()
    }
    return { form: form(values, changed ? '布局已保存' : '') }
  })
  for (const op of ['pause', 'stop'])
    api.register(cmd(op), async () => {
      const response = await api.save({
        action: op === 'pause' && api.state().paused ? 'resume' : op
      })
      return { message: response.message, form: form({}, response.message) }
    })
}

    function evalPropCondition(expr, values) {
      if (!expr) return true
      // Wallpaper conditions are data, not app scripts. Interpret the WE
      // expression subset without eval/Function so script-src stays 'self'.
      var source = String(expr)
      var tokens = []
      var position = 0
      var pattern =
        /\s*(===|!==|==|!=|>=|<=|&&|\|\||[()!<>+*/%-]|-?(?:\d+(?:\.\d*)?|\.\d+)|"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|[A-Za-z_$][\w$]*(?:\.value)?)/y
      var precedence = {
        '||': 1,
        '&&': 2,
        '==': 3,
        '!=': 3,
        '===': 3,
        '!==': 3,
        '>': 4,
        '<': 4,
        '>=': 4,
        '<=': 4,
        '+': 5,
        '-': 5,
        '*': 6,
        '/': 6,
        '%': 6
      }
      try {
        while (source.slice(pattern.lastIndex).trim()) {
          var match = pattern.exec(source)
          if (!match) throw new Error('unsupported condition')
          tokens.push(match[1])
        }
        function atom() {
          var token = tokens[position++]
          if (token === '!') return !atom()
          if (token === '-') return -Number(atom())
          if (token === '+') return Number(atom())
          if (token === '(') {
            var result = expression(1)
            if (tokens[position++] !== ')') throw new Error('unclosed condition')
            return result
          }
          if (token === 'true') return true
          if (token === 'false') return false
          if (token === 'null') return null
          if (!token) throw new Error('missing value')
          if (/^(?:\d|\.\d)/.test(token)) return Number(token)
          if (token[0] === '"') return JSON.parse(token)
          if (token[0] === "'") return token.slice(1, -1).replace(/\\(['\\])/g, '$1')
          if (/^[A-Za-z_$][\w$]*(?:\.value)?$/.test(token)) {
            var name = token.replace(/\.value$/, '')
            return Object.prototype.hasOwnProperty.call(values, name) ? values[name] : undefined
          }
          throw new Error('invalid value')
        }
        function expression(minimum) {
          var left = atom()
          while ((precedence[tokens[position]] || 0) >= minimum) {
            var op = tokens[position++]
            var right = expression(precedence[op] + 1)
            switch (op) {
              case '||':
                left = left || right
                break
              case '&&':
                left = left && right
                break
              // WE uses both coercing and strict comparisons in project.json.
              case '==':
                left = left == right
                break
              case '!=':
                left = left != right
                break
              case '===':
                left = left === right
                break
              case '!==':
                left = left !== right
                break
              case '>':
                left = left > right
                break
              case '<':
                left = left < right
                break
              case '>=':
                left = left >= right
                break
              case '<=':
                left = left <= right
                break
              case '+':
                left = left + right
                break
              case '-':
                left = left - right
                break
              case '*':
                left = left * right
                break
              case '/':
                left = left / right
                break
              case '%':
                left = left % right
                break
            }
          }
          return left
        }
        var value = expression(1)
        if (position !== tokens.length) throw new Error('unexpected condition token')
        return Boolean(value)
      } catch (_error) {
        return true
      }
    }

