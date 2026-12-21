import { test } from 'node:test'
import assert from 'node:assert/strict'
import { once } from 'node:events'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { createApp } from './server.mjs'

const bv = 'BV1234567890'
const song = {bvid:bv,title:'试听',uploader:'作者',duration_ms:2000}
const provider = {
  ready:()=>true,close(){},
  async query(op,key,{cid}={}) {
    if (op==='stream') return ['https://audio.bilivideo.com/'+cid]
    if (op==='video') return [1,2].map(cid=>({...song,cid}))
    return [song]
  }
}

async function start(t,overrides={}) {
  const server = createApp({file:':memory:',provider,...overrides})
  server.listen(0,'127.0.0.1')
  await once(server,'listening')
  const stop = () => new Promise(done=>server.close(done))
  t.after(async()=>{if(server.listening) await stop()})
  const root = 'http://127.0.0.1:'+server.address().port
  const api = async (path,method='GET',name,expected=200,headers={'x-lemusic':'1'})=>{
    const res = await fetch(root+'/api/v1'+path,{method,headers,body:name===undefined?undefined:JSON.stringify({name})})
    assert.equal(res.status,expected,path)
    return res.json()
  }
  return {api,stop,root}
}

test('playlists, favorite isolation, multiple parts, persistence',async t=>{
  const dir = mkdtempSync(join(tmpdir(),'lemusic-'))
  const file = join(dir,'test.db')
  const {api,stop} = await start(t,{file})
  await api('/playlists','POST',' ',400)
  const {id} = await api('/playlists','POST','夜跑')
  await api('/playlists','POST',' 夜跑 ',409)
  await api('/playlists/1','DELETE',undefined,403)
  await api('/playlists/1','PATCH','不可修改',403)
  await api('/playlists/'+id,'PATCH','晨跑')
  const favorite = '/playlists/1/tracks/'+bv
  const ordinary = '/playlists/'+id+'/tracks/'+bv
  await api(favorite,'PUT')
  await api(favorite+'-1','PUT')
  await api(ordinary,'PUT')
  await api(ordinary+'-2','PUT')
  assert.deepEqual((await api('/playlists')).map(x=>x.count),[1,2])
  await api(favorite+'-1','DELETE')
  await stop()
  const again = await start(t,{file})
  const list = await again.api('/playlists/'+id)
  assert.equal(list.name,'晨跑')
  assert.deepEqual(list.tracks.map(x=>x.cid),[1,2])
  await again.api('/playlists/'+id,'DELETE')
  assert.equal((await again.api('/playlists'))[0].count,0)
  await again.stop()
  rmSync(dir,{recursive:true})
})

test('search, chart, limits and cross-site protection',async t=>{
  const {api,root}=await start(t)
  assert.equal((await fetch(root+'/healthz')).status,200)
  assert.equal((await api('/search?q=乐')).tracks[0].id,bv)
  assert.equal((await api('/search?q=https://www.bilibili.com/video/'+bv)).tracks.length,2)
  assert.equal((await api('/charts?rid=28')).tracks.length,1)
  await api('/search?q=','GET',undefined,400)
  await api('/charts?rid=999','GET',undefined,400)
  await api('/playlists','POST','拒绝',403,{})
  await api('/playlists/1/tracks/'+bv+'-5','PUT',undefined,404)
  await api('/unknown','GET',undefined,404)
})

test('audio range, redirect filtering and 416',async t=>{
  let calls=0
  const {root}=await start(t,{request:async(url,{headers})=>{
    calls++
    assert.equal(url.hostname,'audio.bilivideo.com')
    if (url.pathname==='/2') return Response.redirect('https://example.com/audio')
    assert.equal(headers.range,'bytes=2-3')
    return new Response('cd',{status:206,headers:{'content-range':'bytes 2-3/4'}})
  }})
  const play = (cid,range)=>fetch(root+'/api/v1/tracks/'+bv+'-'+cid+'/audio',{headers:{range}})
  const reply = await play(1,'bytes=2-3')
  assert.equal(reply.status,206)
  assert.equal(reply.headers.get('content-range'),'bytes 2-3/4')
  assert.equal(await reply.text(),'cd')
  assert.equal((await play(1,'bytes=-')).status,416)
  assert.equal((await play(2,'bytes=0-')).status,502)
  assert.equal(calls,2)
})
