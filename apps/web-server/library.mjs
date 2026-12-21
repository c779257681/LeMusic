import { DatabaseSync } from 'node:sqlite'

export function fail(status, message) {
  throw Object.assign(new Error(message), { status })
}

export function library(file) {
  const db = new DatabaseSync(file)
  db.exec(`PRAGMA foreign_keys=ON;
    PRAGMA journal_mode=WAL;
    CREATE TABLE IF NOT EXISTS playlists (
      id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT UNIQUE NOT NULL COLLATE NOCASE
    );
    INSERT OR IGNORE INTO playlists VALUES(1,'我喜欢');
    CREATE TABLE IF NOT EXISTS tracks (
      id TEXT PRIMARY KEY, metadata TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS entries (
      seq INTEGER PRIMARY KEY AUTOINCREMENT,
      list INTEGER REFERENCES playlists(id) ON DELETE CASCADE,
      track TEXT REFERENCES tracks(id), UNIQUE(list,track)
    );
    PRAGMA user_version=1;`)
  function requireList(id) {
    const list = db.prepare('SELECT * FROM playlists WHERE id=?').get(id)
    if (!list) fail(404,'歌单不存在')
    return list
  }
  return {
    close: () => db.close(),
    health: () => db.prepare('SELECT count(*) FROM playlists').get(),
    lists() {
      return db.prepare(`SELECT id,name,
        (SELECT count(*) FROM entries WHERE list=p.id) AS count,
        (SELECT json_extract(metadata,'$.cover_url') FROM entries e JOIN tracks t ON t.id=e.track
          WHERE list=p.id ORDER BY seq LIMIT 1) AS cover
        FROM playlists p ORDER BY id`).all()
    },
    detail(id) {
      const list = requireList(id)
      const tracks = db.prepare(`SELECT metadata FROM entries JOIN tracks ON track=id
        WHERE list=? ORDER BY seq`).all(id).map(row => JSON.parse(row.metadata))
      return { ...list, tracks }
    },
    change(id, value, remove = false) {
      if (id === 1) fail(403,'不能修改默认歌单')
      if (id != null) requireList(id)
      if (remove) {
        db.prepare('DELETE FROM playlists WHERE id=?').run(id)
        return { id }
      }
      const name = typeof value === 'string' ? value.trim() : ''
      if (!name || [...name].length > 40) fail(400,'请输入 1–40 个字符的歌单名')
      if (db.prepare('SELECT id FROM playlists WHERE name=? AND id<>?').get(name,id ?? 0))
        fail(409,'歌单名已存在')
      if (id == null) id = db.prepare('INSERT INTO playlists(name) VALUES(?)').run(name).lastInsertRowid
      else db.prepare('UPDATE playlists SET name=? WHERE id=?').run(name,id)
      return { id, name }
    },
    track(id, trackId, metadata) {
      requireList(id)
      if (metadata) {
        db.exec('BEGIN')
        try {
          db.prepare('INSERT OR REPLACE INTO tracks VALUES(?,?)').run(trackId,JSON.stringify(metadata))
          db.prepare('INSERT OR IGNORE INTO entries(list,track) VALUES(?,?)').run(id,trackId)
          db.exec('COMMIT')
        } catch (err) {
          db.exec('ROLLBACK')
          throw err
        }
      } else db.prepare('DELETE FROM entries WHERE list=? AND track=?').run(id,trackId)
      return { id, trackId }
    }
  }
}
