// Run after npm run build. Uses a disposable profile and DB, never the user's browser data.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { once } from 'node:events'
import { spawn } from 'node:child_process'
import { cpSync,mkdtempSync,readFileSync,writeFileSync,rmSync,existsSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { createApp } from '../web-server/server.mjs'

const browser=process.env.CHROME_BIN || 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe'
const song={bvid:'BV1234567890',title:'长歌名'.repeat(36),uploader:'音乐人',duration_ms:60000}
const provider={
  ready:()=>true,close(){},
  async query(op){
    if(op==='video') return [{...song,cid:1}]
    return [song,{...song,bvid:'BV1234567891',title:'第二首'}]
  }
}

async function smoke(){
  const get=s=>document.querySelector(s)
  const wait=async s=>{
    for(let n=0;n<250;n++){
      if(get(s)) return get(s)
      await new Promise(r=>setTimeout(r,20))
    }
    throw Error('Missing '+s)
  }
  try {
    await wait('.tracks .identity')
    const small=innerWidth<768
    const tab=get('nav')
    if((tab.getBoundingClientRect().top>innerHeight/2)!==small) throw Error('navigation')
    const check=()=>{
      if(document.documentElement.scrollWidth>innerWidth || get('article').scrollWidth>get('article').clientWidth+1)
        throw Error('horizontal overflow')
    }
    check()
    const input=get('header input')
    input.value='测试'
    input.dispatchEvent(new Event('input'))
    get('header form').requestSubmit()
    await wait('header input')
    await new Promise(r=>setTimeout(r,180))
    if(!location.hash.includes('search')) throw Error('search route')
    ;(await wait(small?'.row .identity':'.row .num')).click()
    await wait('footer')
    get('footer .next').click()
    await new Promise(r=>setTimeout(r,30))
    if(!get('footer').innerText.includes('第二首')) throw Error('next')
    const width=innerWidth
    const player=window.player
    if(!player || player.paused) throw Error('not playing')
    player.currentTime=30
    player.ontimeupdate()
    for(const size of [small?1200:390,width]){
      frameElement.width=size
      await new Promise(r=>setTimeout(r,60))
      check()
      if(innerWidth!==size || player!==window.player || player.paused || !get('.progress').innerText.includes('0:30')) throw Error('resize')
    }
    get('.actions button').click()
    await wait('.actions .liked')
    get('footer .identity').click()
    await wait('footer.full')
    get('.collapse').click()
    await new Promise(r=>setTimeout(r,100))
    get('nav button:last-child').click()
    ;(await wait('article .heading .soft')).click()
    const name=await wait('dialog[open] input')
    name.value=innerWidth+'夜跑'
    name.dispatchEvent(new Event('input'))
    get('dialog form').requestSubmit()
    await wait('.summary')
    check()
    if(!get('.summary').innerText.includes('夜跑')) throw Error('playlist')
    for(let i=0;i<2;i++){
      get('footer .volume button:last-child').click()
      const buttons=await wait('dialog[open] section>button:last-of-type')
      if(!buttons.textContent.includes(name.value)) throw Error('wrong playlist')
      buttons.click()
      await wait('.tracks .identity')
      await new Promise(r=>setTimeout(r,180))
    }
    if(document.querySelectorAll('.tracks .identity').length!==1) throw Error('duplicate')
    document.body.textContent='OK '+innerWidth
  } catch(e) {document.body.textContent='FAIL '+innerWidth+' '+e.message+' '+document.body.innerText.slice(0,180)}
}

test('responsive app interactions',{skip:!existsSync(browser),timeout:90000},async t=>{
  const folder=mkdtempSync(join(tmpdir(),'lemusic-smoke-'))
  const dist=join(folder,'dist')
  cpSync(join(import.meta.dirname,'dist'),dist,{recursive:true})
  const html=readFileSync(join(dist,'index.html'),'utf8')
  writeFileSync(join(dist,'index.html'),html.replace('</head>','<script src="/assets/smoke.js"></script></head>'))
  writeFileSync(join(dist,'assets/smoke.js'),`
    window.Audio=class {
      constructor(){window.player=this}
      paused=true
      async play(){this.paused=false;this.onplaying()}
      pause(){this.paused=true;this.onpause()}
    };
    (${smoke.toString()})().then(()=>parent.postMessage(document.body.textContent,location.origin));`)
  const app=createApp({file:':memory:',provider,dist})
  // Edge on Windows enforces a minimum outer width. Measure an exact CSS viewport in a same-origin test frame.
  const handler=app.listeners('request')[0]
  app.removeListener('request',handler)
  app.on('request',(req,res)=>{
    if(req.url.startsWith('/frame/')){
      const w=Number(req.url.split('/').pop())
      res.setHeader('content-type','text/html')
      return res.end('<body><iframe width="'+w+'" height="844" src="/"></iframe><script>onmessage=e=>document.body.textContent=e.data</script></body>')
    }
    const header=res.setHeader.bind(res)
    res.setHeader=(name,value)=>header(name, name==='content-security-policy'?value.replace("frame-ancestors 'none'","frame-ancestors 'self'"):value)
    handler(req,res)
  })
  app.listen(0,'127.0.0.1')
  await once(app,'listening')
  t.after(()=>{
    app.close()
    try {rmSync(folder,{recursive:true,maxRetries:3})} catch {console.warn('Temporary profile in use:',folder)}
  })
  for(const width of [390,1440,768,360,1024]){
    const proc=spawn(browser,['--headless=new','--disable-gpu','--no-first-run','--disable-background-networking',
      '--user-data-dir='+join(folder,'profile'+width),'--window-size='+width+',844','--force-device-scale-factor=1',
      '--virtual-time-budget=9000','--dump-dom','http://127.0.0.1:'+app.address().port+'/frame/'+width],
      {windowsHide:true,timeout:15000})
    let output=''
    proc.stdout.setEncoding('utf8').on('data',s=>output+=s)
    proc.stderr.resume()
    await once(proc,'close')
    const body=output.split('<body')[1]?.split('</body>')[0] || output
    assert.ok(body.includes('OK '+width),body.slice(0,600))
    console.log(width,'passed')
  }
})
