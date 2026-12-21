import { spawn } from 'node:child_process'
import { createInterface } from 'node:readline'
import { pipeline } from 'node:stream/promises'
import { fail } from './library.mjs'

export function worker(binary) {
  const child = spawn(binary, [], { stdio:['pipe','pipe','inherit'], windowsHide:true })
  const pending = new Map()
  let seq = 0
  function stopped() {
    for (const done of pending.values()) done({ error:503 })
  }
  child.once('exit',stopped)
  child.once('error',stopped)
  child.stdin.on('error',stopped)
  createInterface({ input:child.stdout }).on('line',line => {
    try {
      const result = JSON.parse(line)
      pending.get(result.id)?.(result)
    } catch { child.kill() }
  })
  return {
    ready: () => !!child.pid && child.exitCode === null && !child.signalCode && child.stdin.writable,
    close: () => child.kill(),
    async query(op,key,params={}) {
      if (!this.ready()) fail(503,'音源服务未就绪')
      if (pending.size >= 12) fail(429,'请求过多，请稍后再试')
      const id = ++seq
      const result = await new Promise(resolve => {
        const timer = setTimeout(() => pending.get(id)?.({error:504}),30000)
        pending.set(id,msg => {
          clearTimeout(timer)
          pending.delete(id)
          resolve(msg)
        })
        child.stdin.write(JSON.stringify({id,op,key,...params})+'\n')
      })
      if (result.error || !Array.isArray(result.data)) {
        const message = {429:'音源请求受限，请稍后再试',504:'音源请求超时'}[result.error]
        fail(result.error || 502,message || '暂时无法访问 B 站音源，请稍后重试')
      }
      return result.data
    }
  }
}

export function cached(load, ttl, max) {
  const cache = new Map()
  return key => {
    const old = cache.get(key)
    if (old?.expires > Date.now()) return old.value
    if (cache.size >= max) cache.delete(cache.keys().next().value)
    const value = load(key).catch(err => {
      if (cache.get(key)?.value === value) cache.delete(key)
      throw err
    })
    cache.set(key,{value,expires:Date.now()+ttl})
    return value
  }
}

async function upstream(raw, headers, signal, request) {
  let url = new URL(raw)
  for (let i=0;i<4;i++) {
    if (!/^https?:$/.test(url.protocol) || url.username || url.password || url.port ||
      !/(^|\.)(bilivideo\.com|bilivideo\.cn|akamaized\.net|bilibili\.com|hdslb\.com)$/.test(url.hostname))
      throw Error('unsupported origin')
    url.protocol = 'https:'
    const reply = await request(url,{headers,signal,redirect:'manual'})
    if (![301,302,303,307,308].includes(reply.status)) return reply
    await reply.body?.cancel()
    url = new URL(reply.headers.get('location'),url)
  }
  throw Error('redirect limit')
}

export async function stream(req,res,urls,request=fetch) {
  const headers = {referer:'https://www.bilibili.com/', 'user-agent':'Mozilla/5.0', 'accept-encoding':'identity'}
  if (req.headers.range) {
    if (!/^bytes=(?:\d+-\d*|-\d+)$/.test(req.headers.range)) fail(416,'不支持该播放范围')
    headers.range = req.headers.range
  }
  const controller = new AbortController()
  res.once('close',()=>controller.abort())
  for (const raw of urls.slice(0,3)) {
    const timer = setTimeout(()=>controller.abort(),25000)
    try {
      const reply = await upstream(raw,headers,controller.signal,request)
      clearTimeout(timer)
      if (![200,206,416].includes(reply.status)) {
        await reply.body?.cancel()
        continue
      }
      res.statusCode = reply.status
      res.setHeader('accept-ranges','bytes')
      res.setHeader('content-type','audio/mp4')
      for (const k of ['content-range','content-length']) {
        if (reply.headers.has(k)) res.setHeader(k,reply.headers.get(k))
      }
      if (req.method==='HEAD' || reply.status===416) {
        await reply.body?.cancel()
        res.removeHeader('content-length')
        return res.end()
      }
      return await pipeline(reply.body,res)
    } catch {
      if (res.destroyed || res.headersSent) return res.destroy()
    } finally { clearTimeout(timer) }
  }
  fail(502,'音频暂时不可用')
}
