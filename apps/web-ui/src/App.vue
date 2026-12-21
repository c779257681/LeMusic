<script setup>
import { ref,computed,reactive,watch,onMounted,nextTick } from 'vue'
import { AudioLines, House, Compass, Library, Plus, Heart, Search, ChevronLeft, ChevronRight, ChevronDown, Play, ListPlus, Ellipsis, Trash2, Pencil, X, Volume2, VolumeX, RefreshCw, LoaderCircle, Check } from 'lucide-vue-next'
import Controls from './Controls.vue'
import Cover from './Cover.vue'
import { usePlayer } from './player'

const history=window.history
const charts = {3:'音乐热榜',28:'原创音乐',29:'音乐现场',30:'虚拟歌手',31:'翻唱精选',59:'器乐演奏'}
const channels=[3,28,29,31,30,59]
const tabs=[['home','首页',House],['charts','音乐馆',Compass],['mine','我的',Library]]
const route=ref(location.hash.slice(1)||'home')
const section=computed(()=>route.value.split('/')[0])
const key=computed(()=>route.value.slice(section.value.length+1))
const lists=ref([]), liked=ref([]), rows=ref([]), recent=ref(JSON.parse(localStorage.getItem('recent')||'[]'))
const featured=computed(()=>recent.value.map(id=>lists.value.find(l=>l.id===id)).filter(Boolean).slice(0,5))
const list=computed(()=>section.value==='list' && lists.value.find(l=>l.id===Number(key.value)))
const input=ref(''), searchBox=ref(), content=ref(), more=ref(false), loading=ref(false), problem=ref(''), toast=ref('')
const page=ref(1), dialog=ref(), layer=ref(''), full=ref(false), selected=ref(), name=ref(''), busy=ref(false)
const title=computed(()=>list.value?.name || (section.value==='search'?'“'+inputTerm()+'” 的搜索结果':charts[key.value]||'音乐热榜'))
let timer, controller, generation=0
const positions=new Map()
const focused=ref('')
function rowClick(t,i) {
  focused.value=t.id
  if (window.matchMedia('(max-width:767px), (pointer:coarse)').matches) p.play(rows.value,i)
}
function playDesktop(i) {
  if (!window.matchMedia('(max-width:767px), (pointer:coarse)').matches) p.play(rows.value,i)
}
function notify(text) {
  toast.value=text
  clearTimeout(timer)
  timer=setTimeout(()=>toast.value='',3200)
}
const p=reactive(usePlayer(notify))
const matches=(a,b)=>a && b && a.bvid===b.bvid && (a.cid===b.cid || (!a.cid && b.first) || (!b.cid && a.first))
const favorite=t=>liked.value.some(l=>matches(t,l))
function time(s) {
  const v=Math.floor(s||0)
  return Math.floor(v/60)+':'+String(v%60).padStart(2,'0')
}
function inputTerm(){
  try {return decodeURIComponent(key.value)} catch {return ''}
}
async function api(path,method='GET',body,signal) {
  const response=await fetch('/api/v1'+path,{method,signal,headers:{'X-LeMusic':'1','Content-Type':'application/json'},body:body?JSON.stringify(body):undefined})
  const result=await response.json()
  if(!response.ok) throw Error(result.message)
  return result
}
async function library(){
  const id=++generation
  try {
    const [all,likes]=await Promise.all([api('/playlists'),api('/playlists/1')])
    if(id!==generation) return
    lists.value=all
    liked.value=likes.tracks
    if(section.value==='list') await load()
  } catch(e) { notify(e.message) }
}
async function load(append=false) {
  controller?.abort()
  controller=new AbortController()
  const signal=controller.signal
  const next=append?page.value+1:1
  loading.value=true
  problem.value=''
  try {
    if(section.value==='mine') return
    let path='/charts?rid='+(section.value==='charts'?key.value||3:3)
    if(section.value==='list') path='/playlists/'+key.value
    if(section.value==='search') path='/search?q='+encodeURIComponent(inputTerm())+'&page='+next
    const data=await api(path,'GET',null,signal)
    if(signal.aborted) return
    rows.value=append?[...new Map([...rows.value,...data.tracks].map(t=>[t.id,t])).values()]:data.tracks
    more.value=data.more
    page.value=next
  } catch(e) { if(!signal.aborted) problem.value=e.message }
  finally { if(!signal.aborted) loading.value=false }
}
function go(to){
  if(to===route.value) load()
  else location.hash=to
}
function search(){
  if(input.value.trim()) {
    go('search/'+encodeURIComponent(input.value.trim()))
    searchBox.value.blur()
  }
}
async function routeChanged(){
  positions.set(route.value,content.value.scrollTop)
  route.value=location.hash.slice(1)||'home'
  focused.value=''
  rows.value=[]
  more.value=false
  if(section.value==='search') input.value=inputTerm()
  if(section.value==='list'){
    const id=Number(key.value)
    recent.value=[id,...recent.value.filter(v=>v!==id)].slice(0,8)
    localStorage.setItem('recent',JSON.stringify(recent.value))
  }
  await load()
  await nextTick()
  content.value.scrollTop=positions.get(route.value)||0
}
function open(kind,track=null){
  selected.value=track
  name.value=kind==='rename'?list.value.name:''
  if(!layer.value) history.pushState({...history.state,layer:true},'')
  layer.value=kind
  if(!dialog.value.open) dialog.value.showModal()
  nextTick(()=>{
    dialog.value.querySelector('input')?.focus()
    dialog.value.querySelector('.activeTrack')?.scrollIntoView({block:'nearest'})
  })
}
function close(){
  if(history.state?.layer || history.state?.full) history.back()
  else {layer.value='';dialog.value.close();full.value=false}
}
function expand(){
  history.pushState({full:true},'')
  full.value=true
}
function showList(id){
  if(layer.value) {
    dialog.value.close()
    layer.value=''
    history.replaceState({},'',location.href)
  }
  go('list/'+id)
}
window.addEventListener('popstate',()=>{
  if(!history.state?.layer) {layer.value='';dialog.value?.close()}
  full.value=!!history.state?.full && !!p.current
})
window.addEventListener('hashchange',routeChanged)
window.addEventListener('keydown',e=>{
  if(e.code==='Space' && e.target===document.body && p.current && !layer.value){
    e.preventDefault()
    p.toggle()
  }
  if(e.key==='Escape' && !layer.value && full.value) close()
})
document.addEventListener('visibilitychange',()=>{if(!document.hidden) library()})
watch(()=>p.current,t=>{if(!t) full.value=false})
onMounted(()=>{
  history.replaceState({},'',location.href)
  library()
  if(section.value!=='list') routeChanged()
  else {recent.value=[Number(key.value),...recent.value.filter(v=>v!==Number(key.value))].slice(0,8)}
})
async function mutate(action,message,dismiss=true){
  if(busy.value) return
  busy.value=true
  try {
    await action()
    if(dismiss && layer.value) close()
    await library()
    notify(message)
  } catch(e) {notify(e.message)}
  finally {busy.value=false}
}
const entry=(id,t,remove=false)=>api('/playlists/'+id+'/tracks/'+t.id,remove?'DELETE':'PUT')
function like(t){
  const old=liked.value.find(item=>matches(item,t))
  mutate(()=>entry(1,old||t,!!old),old?'已取消收藏':'已加入我喜欢',layer.value==='actions')
}
function save(){
  const id=list.value?.id
  if(layer.value==='delete') return mutate(async()=>{
    await api('/playlists/'+id,'DELETE')
    showListHome()
  },'歌单已删除',false)
  if(layer.value==='rename') return mutate(()=>api('/playlists/'+id,'PATCH',{name:name.value}),'歌单已改名')
  mutate(async()=>{
    const created=await api('/playlists','POST',{name:name.value})
    if(selected.value) {
      try {await entry(created.id,selected.value)}
      catch (e) {await library();layer.value='add';throw Error('歌单已创建，歌曲添加失败，请重试')}
    } else showList(created.id)
  },selected.value?'已创建并加入歌单':'已创建歌单')
}
function showListHome(){
  dialog.value.close()
  layer.value=''
  history.replaceState({},'',location.href)
  go('mine')
}
function cardPlay(id) {
  api('/playlists/'+id).then(r=>r.tracks.length?p.play(r.tracks):notify('歌单还是空的')).catch(e=>notify(e.message))
}
</script>

<template>
<div class="app" :class="{hasTrack:p.current}">
  <aside>
    <div class="brand"><i><AudioLines/></i>LeMusic</div>
    <nav>
      <button v-for="[id,label,icon] in tabs" :key="id" :class="{active:section===id}" @click="go(id)" :title="label"><component :is="icon"/><span>{{label}}</span></button>
    </nav>
    <div class="library">
      <small>我的音乐</small>
      <button title="我喜欢" :class="{active:list?.id===1}" @click="go('list/1')"><Heart/><span>我喜欢</span></button>
      <small>创建的歌单<button title="新建歌单" @click="open('new')"><Plus/></button></small>
      <button v-for="item in lists.slice(1)" :key="item.id" :title="item.name" :class="{active:item.id===list?.id}" @click="go('list/'+item.id)"><Cover :src="item.cover"/><span>{{item.name}}</span></button>
    </div>
  </aside>
  <main>
    <header>
      <button title="后退" @click="history.back()"><ChevronLeft/></button>
      <button title="前进" @click="history.forward()"><ChevronRight/></button>
      <form @submit.prevent="search"><Search/><input ref="searchBox" v-model="input" placeholder="搜索歌曲、歌手或粘贴 BV 号" type="search" maxlength="160" aria-label="搜索音乐"><button v-if="input" type="submit">搜索</button></form>
      <button class="refresh" title="刷新" @click="library();section!=='list' && load()"><RefreshCw/></button>
    </header>
    <article ref="content">
      <template v-if="section==='home'">
        <h1>音乐精选</h1>
        <div class="banners">
          <button v-for="(id,i) in channels.slice(0,3)" :key="id" @click="go('charts/'+id)">
            <small>{{['TOP HITS','ORIGINAL','LIVE SESSION'][i]}}</small>
            <b>{{charts[id]}}</b><span><ChevronRight/></span>
            <div v-if="!i" class="vinyl"></div>
            <div v-else-if="i===1" class="tape"><i></i></div>
            <div v-else class="waves"><i v-for="h in [34,53,76,42,89,63,36,72,45,23]" :key="h" :style="{height:h+'%'}"></i></div>
          </button>
        </div>
      </template>
      <template v-if="section==='mine'||(section==='home'&&featured.length)">
        <div class="heading"><h2>{{section==='mine'?'我的歌单':'最近打开'}}</h2>
          <button v-if="section==='mine'" class="soft" @click="open('new')"><Plus/>新建歌单</button>
        </div>
        <div class="cards">
          <div v-for="item in (section==='mine'?lists:featured)" :key="item.id">
            <button @click="go('list/'+item.id)"><Cover :src="item.cover"/><b>{{item.name}}</b><small>{{item.count}} 首</small></button>
            <button title="播放歌单" @click="cardPlay(item.id)"><Play fill="currentColor"/></button>
          </div>
        </div>
      </template>
      <template v-if="section!=='mine'">
        <template v-if="section==='charts'">
          <h1>音乐馆</h1>
          <div class="filters"><button v-for="id in channels" :class="{on:id===Number(key||3)}" :key="id" @click="go('charts/'+id)">{{charts[id]}}</button></div>
        </template>
        <div v-if="list" class="summary">
          <Cover :src="list.cover"/>
          <div><small>歌单 · {{list.count}} 首</small><h1>{{list.name}}</h1>
          <div v-if="list.id!==1"><button @click="open('rename')"><Pencil/>改名</button><button @click="open('delete')"><Trash2/>删除</button></div></div>
        </div>
        <div class="heading">
          <h2>{{list?'歌曲列表':title}}</h2>
          <button v-if="rows.length" class="primary" @click="p.play(rows)"><Play fill="currentColor"/>播放全部</button>
        </div>
        <div v-if="rows.length" class="tracks">
          <div class="row labels"><span>#</span><span>歌曲</span><span>UP 主</span><span>时长</span><span>操作</span></div>
          <div v-for="(t,i) in rows" :key="t.id" class="row" :class="{activeTrack:matches(t,p.current),focused:focused===t.id}" @click="rowClick(t,i)" @dblclick="playDesktop(i)" @contextmenu.prevent="open('actions',t)">
            <button class="num" title="播放歌曲" @click.stop="p.play(rows,i)"><AudioLines v-if="matches(t,p.current)"/><template v-else>{{String(i+1).padStart(2,'0')}}</template><Play class="rowPlay" fill="currentColor"/></button>
            <button class="identity" @click.stop="rowClick(t,i)" @keydown.enter.prevent="p.play(rows,i)" @keydown.space.prevent="p.play(rows,i)" :title="t.title"><Cover :src="t.cover_url"/><span>{{t.title}}<small>UP 主 · {{t.uploader}}</small></span></button>
            <span>{{t.uploader}}</span><span>{{time(t.duration_ms/1000)}}</span>
            <div class="actions" @click.stop @dblclick.stop>
              <button :title="favorite(t)?'取消收藏':'收藏'" @click="like(t)"><Heart :class="{liked:favorite(t)}"/></button>
              <button title="加入歌单" @click="open('add',t)"><ListPlus/></button>
              <button title="更多" @click="open('actions',t)"><Ellipsis/></button>
            </div>
          </div>
        </div>
        <div class="empty" v-if="loading"><LoaderCircle class="spin"/>加载中</div>
        <div class="empty" v-else-if="problem">{{problem}}<button class="soft" @click="load(!!rows.length && more)">重试</button></div>
        <div class="empty" v-else-if="!rows.length">{{list?'歌单还是空的，搜索歌曲后即可添加':'没有找到歌曲，试试其他关键词'}}</div>
        <button v-else-if="more" class="soft load" @click="load(true)">加载更多</button>
      </template>
    </article>
  </main>
  <footer v-if="p.current" :class="{full}">
    <button v-if="full" class="collapse" title="收起" @click="close"><ChevronDown/></button>
    <div class="playing">
      <button class="identity" @click="!full && expand()"><Cover :src="p.current.cover_url"/><span>{{p.current.title}}<small>{{p.error?'无法播放，点击重试':'UP 主 · '+p.current.uploader}}</small></span></button>
      <button title="收藏当前歌曲" @click="like(p.current)"><Heart :class="{liked:favorite(p.current)}"/></button>
    </div>
    <div class="center">
      <Controls :p="p" @queue="open('queue')"/>
      <label class="progress">{{time(p.elapsed)}}<input aria-label="播放进度" type="range" min="0" step="0.1" :max="p.duration" :value="p.elapsed" @input="p.seek($event.target.value)">{{time(p.duration)}}</label>
    </div>
    <div class="volume">
      <button title="音量" @click="p.setVolume(p.volume?0:0.8)"><Volume2 v-if="p.volume"/><VolumeX v-else/></button>
      <input type="range" aria-label="音量" min="0" max="1" step="0.01" :value="p.volume" @input="p.setVolume($event.target.value)">
      <button title="加入歌单" @click="open('add',p.current)"><ListPlus/></button>
    </div>
  </footer>
  <dialog ref="dialog" :class="{drawer:layer==='queue'}" @cancel.prevent="close" @click.self="close">
    <section>
      <div class="heading">
        <h3>{{({actions:selected?.title,add:'添加到歌单',new:'新建歌单',rename:'修改歌单名',delete:'删除歌单',queue:'播放队列 · '+p.queue.length})[layer]}}</h3>
        <button title="关闭" @click="close"><X/></button>
      </div>
      <template v-if="layer==='queue'">
        <button class="soft" @click="p.clear();close()"><Trash2/>清空队列</button>
        <div v-for="(t,i) in p.queue" :key="i" class="queueItem" :class="{activeTrack:p.index===i}">
          <button @click="p.select(i)"><Cover :src="t.cover_url"/><span>{{t.title}}</span></button>
          <button title="移出队列" @click="p.remove(i);if(!p.current) close()"><X/></button>
        </div>
      </template>
      <template v-else-if="layer==='actions'">
        <button @click="like(selected)"><Heart/>{{favorite(selected)?'取消收藏':'我喜欢'}}</button>
        <button @click="layer='add'"><ListPlus/>添加到歌单</button>
        <button v-if="list && list.id!==1" @click="mutate(()=>entry(list.id,selected,true),'已移出歌单')"><Trash2/>移出歌单</button>
      </template>
      <template v-else-if="layer==='add'">
        <button @click="layer='new'"><Plus/>新建歌单</button>
        <button v-for="item in lists" :key="item.id" @click="mutate(()=>entry(item.id,selected),'已加入 '+item.name)"><Cover :src="item.cover"/><span>{{item.name}}</span><Check v-if="item.id===1 && favorite(selected)"/></button>
      </template>
      <form v-else @submit.prevent="save">
        <p v-if="layer==='delete'">确定删除「{{list?.name}}」及其中的 {{list?.count}} 条记录？其他歌单不受影响。</p>
        <input v-else v-model="name" required maxlength="40" placeholder="请输入歌单名" aria-label="歌单名">
        <button class="primary" :disabled="busy">{{layer==='delete'?'确认删除':'保存'}}</button>
      </form>
      <div class="toast" v-if="toast">{{toast}}</div>
    </section>
  </dialog>
  <div class="toast" v-if="toast && !layer" role="status">{{toast}}</div>
</div>
</template>
