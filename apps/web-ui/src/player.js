import { ref, computed } from 'vue'

export function usePlayer(notify) {
  const audio = new Audio()
  const queue = ref([])
  const index = ref(-1)
  const current = computed(()=>queue.value[index.value])
  const playing = ref(false)
  const waiting = ref(false)
  const error = ref(false)
  const elapsed = ref(0)
  const duration = ref(0)
  const mode = ref(0)
  const volume = ref(Number(localStorage.getItem('volume') ?? 0.8))
  let retried = false
  function setVolume(v) {
    audio.volume = volume.value = Number(v)
    localStorage.setItem('volume',v)
  }
  setVolume(volume.value)
  async function resume() {
    try { await audio.play() }
    catch (e) {
      if (e.name==='NotAllowedError') {
        waiting.value=false
        notify('请轻点播放继续')
      }
    }
  }
  function select(i,retry=false) {
    if (!queue.value[i]) return
    retried=retry
    index.value=i
    elapsed.value=0
    duration.value=current.value.duration_ms/1000 || 0
    error.value=false
    waiting.value=true
    audio.src='/api/v1/tracks/'+current.value.id+'/audio'+(retry?'?retry=1':'')
    resume()
  }
  function play(rows,i=0) {
    if (!rows.length) return
    queue.value=rows.slice()
    select(i)
  }
  function toggle() {
    if (error.value) select(index.value)
    else if (audio.paused) resume()
    else audio.pause()
  }
  function step(dir,ended=false) {
    const n=queue.value.length
    if (!n) return
    if (ended && mode.value===1) return select(index.value)
    if (mode.value===2 && n>1) return select((index.value+1+Math.floor(Math.random()*(n-1)))%n)
    if (ended && index.value===n-1) return
    select((index.value+dir+n)%n)
  }
  function clear() {
    queue.value=[]
    index.value=-1
    audio.pause()
    audio.removeAttribute('src')
    audio.load()
    elapsed.value=duration.value=0
    waiting.value=error.value=false
  }
  function remove(i) {
    if (queue.value.length===1) return clear()
    queue.value.splice(i,1)
    if (index.value===i) select(i%queue.value.length)
    else if (index.value>i) index.value--
  }
  function seek(v) {
    if (Number.isFinite(audio.duration)) audio.currentTime=Number(v)
  }
  audio.onplaying=()=>{ playing.value=true; waiting.value=false }
  audio.onwaiting=()=>{ waiting.value=true }
  audio.onpause=()=>{ playing.value=false; waiting.value=false }
  audio.ontimeupdate=()=>{ elapsed.value=audio.currentTime }
  audio.ondurationchange=()=>{ if (Number.isFinite(audio.duration)) duration.value=audio.duration }
  audio.onended=()=>step(1,true)
  audio.onerror=()=>{
    if (!current.value || !audio.error) return
    if (!retried) return select(index.value,true)
    waiting.value=playing.value=false
    error.value=true
    notify('音频不可用，请重试或切换下一首')
  }
  return {queue,index,current,playing,waiting,error,elapsed,duration,mode,volume,
    setVolume,select,play,toggle,step,clear,remove,seek}
}
