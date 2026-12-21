import { createServer } from 'node:http'
import { mkdirSync, readFileSync } from 'node:fs'
import { join, resolve, extname } from 'node:path'
import { randomUUID } from 'node:crypto'
import { fail, library } from './library.mjs'
import { cached, stream, worker } from './provider.mjs'

async function readName(req) {
  const chunks = []
  let size = 0
  for await (const chunk of req) {
    if ((size+=chunk.length)>2048) fail(413,'请求过大')
    chunks.push(chunk)
  }
  try { return JSON.parse(Buffer.concat(chunks).toString())?.name }
  catch { fail(400,'请求格式错误') }
}

const base = '/api/v1'
function normalize(row) {
  const {bvid,cid,title,uploader,cover_url,duration_ms} = row
  return {id:cid ? bvid+'-'+cid : bvid,bvid,cid,title,uploader,cover_url,duration_ms}
}

export function createApp({file,provider,dist,request=fetch}) {
  const db = library(file)
  const video = cached(async key => (await provider.query('video',key)).map((row,i)=>({...normalize(row),first:i===0})),600000,256)
  const chart = cached(async key => (await provider.query('charts',key)).map(normalize),180000,6)
  const assets = new Map()
  let active = 0
  const server = createServer(async (req,res)=>{
    res.setHeader('cache-control','no-store')
    res.setHeader('x-content-type-options','nosniff')
    res.setHeader('referrer-policy','no-referrer')
    res.setHeader('content-security-policy',"default-src 'self'; img-src 'self' data: https://*.hdslb.com; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'")
    const json = data => {
      res.setHeader('content-type','application/json; charset=utf-8')
      res.end(JSON.stringify(data))
    }
    const method = req.method
    const read = method==='GET' || method==='HEAD'
    try {
      const {pathname:path,searchParams:q} = new URL(req.url,'http://localhost')
      if (path==='/healthz' && read) {
        db.health()
        if (!provider.ready()) fail(503,'音源服务未就绪')
        return json({ok:true})
      }
      if (!path.startsWith('/api/')) {
        if (!read) fail(405,'方法不支持')
        const asset = path.startsWith('/assets/')
        if (asset && !/^\/assets\/[\w.-]+\.(js|css)$/.test(path)) fail(404,'资源不存在')
        const key = asset ? path.slice(1) : 'index.html'
        if (!assets.has(key)) {
          try { assets.set(key,readFileSync(join(dist,key))) }
          catch { fail(404,'前端资源不存在') }
        }
        res.setHeader('content-type',({'.js':'text/javascript','.css':'text/css','.html':'text/html'})[extname(key)]+'; charset=utf-8')
        return res.end(assets.get(key))
      }
      if (!path.startsWith(base+'/')) fail(404,'接口不存在')
      if (!read && (req.headers['x-lemusic']!=='1' || req.headers['sec-fetch-site']==='cross-site'))
        fail(403,'禁止跨站写入')
      const route = path.slice(base.length)
      if (read && route==='/search') {
        const term = q.get('q')?.trim()
        const page = Number(q.get('page') || 1)
        if (!term || term.length>160 || !Number.isInteger(page) || page<1 || page>100) fail(400,'请检查搜索词或页码')
        const bv = term.match(/BV[a-zA-Z0-9]{10}/)?.[0]
        const tracks = bv ? await video(bv) : (await provider.query('search',term,{page})).map(normalize)
        return json({tracks,page,more:!bv && tracks.length>=20 && page<100})
      }
      if (read && route==='/charts') {
        const rid = q.get('rid') || '3'
        if (!['3','28','29','30','31','59'].includes(rid)) fail(400,'未知分区')
        return json({tracks:await chart(rid)})
      }
      const parts = route.match(/^\/videos\/(BV\w{10})\/tracks$/)
      if (read && parts) return json({tracks:await video(parts[1])})
      const list = route.match(/^\/playlists(?:\/([1-9]\d{0,12}))?$/)
      if (list) {
        const id = list[1] ? Number(list[1]) : null
        if (read) return json(id ? db.detail(id) : db.lists())
        if ((id && method==='PATCH') || (!id && method==='POST')) return json(db.change(id,await readName(req)))
        if (id && method==='DELETE') return json(db.change(id,null,true))
      }
      const audio = route.match(/^\/tracks\/(BV[a-zA-Z0-9]{10})(?:-(\d{1,16}))?\/audio$/)
      const entry = route.match(/^\/playlists\/([1-9]\d{0,12})\/tracks\/(BV[a-zA-Z0-9]{10})(?:-(\d{1,16}))?$/)
      if ((audio && read) || (entry && ['PUT','DELETE'].includes(method))) {
        const [,bvid,cid] = audio || entry.slice(1)
        const id = entry && Number(entry[1])
        if (method==='DELETE' && cid) return json(db.track(id,bvid+'-'+cid))
        const rows = await video(bvid)
        const track = cid ? rows.find(r=>String(r.cid)===cid) : rows[0]
        if (!track) fail(404,'找不到对应分 P')
        if (entry) return json(db.track(id,track.id,method==='PUT' ? track : null))
        if (active>=8) fail(429,'播放连接过多')
        active++
        try {
          const urls = await provider.query('stream',bvid,{cid:track.cid})
          if (!res.destroyed) await stream(req,res,urls,request)
          return
        } finally { active-- }
      }
      fail(404,'接口不存在')
    } catch (e) {
      if (res.headersSent || res.destroyed) return res.destroy()
      const requestId = randomUUID()
      if (!e.status) console.error(requestId,e.code || e.name)
      res.statusCode = e.status || 500
      json({code:res.statusCode,message:e.status ? e.message : '服务暂时不可用',requestId})
    }
  })
  server.once('close',()=>{ db.close(); provider.close() })
  return server
}

if (import.meta.main) {
  const dir = process.env.DATA_DIR || join(import.meta.dirname,'data')
  mkdirSync(dir,{recursive:true})
  const provider = worker(process.env.PROVIDER_BIN || resolve(import.meta.dirname,'../../target/debug/lemusic-web-provider'+(process.platform==='win32'?'.exe':'')))
  const server = createApp({file:join(dir,'lemusic.db'),provider,dist:resolve(import.meta.dirname,'../web-ui/dist')})
  const host = process.env.HOST || '127.0.0.1'
  const port = Number(process.env.PORT || 8080)
  server.listen(port,host,()=>console.log(`LeMusic http://${host}:${port}`))
  for (const signal of ['SIGINT','SIGTERM']) process.once(signal,()=>{
    server.close()
    server.closeAllConnections()
  })
}
