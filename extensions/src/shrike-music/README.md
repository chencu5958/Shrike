# Shrike Music (`shrike-music`)

The official music player of the Shrike phone display (690 x 1206).

**It ships with no source.** The manifest declares no `net.allow`, nothing is
preconfigured, and no third-party API is called. On first launch the app shows
the empty state `未配置音源`; music starts once you add a source that
implements the contract below and grant its host in `shrike.ini`.

## Adding a source

1. Add the host in the package's `shrike.ini` (one `ext:host` item per host,
   exact name or `*.suffix`):

   ```ini
   net = shrike-music:music.example.com, shrike-music:*.cdn.example.com
   ```

   The host of the API base and every host of a `stream` / `cover` URL must
   be granted. The manifest itself stays empty; this grant is the package
   owner's decision.

2. Open **Shrike Music → 音源 → ＋ 添加音源**, type the API base URL
   (`https://music.example.com/api`, plain ASCII, no IME) and press Accept.
   The source is saved in `shrike.storage.plain` (keys `sources` and `active`)
   and becomes the source in use. Selecting another row switches to it;
   `删除当前音源` removes the source in use.

## Shrike Music Source v1

A source is an HTTP(S) endpoint that serves JSON (UTF-8). `{base}` is the URL
you enter; trailing slashes are stripped. All endpoints are `GET`.

| Endpoint | Answer |
| --- | --- |
| `{base}/charts` | `{ "charts": [ Chart ] }` — the playlists shown under 推荐 |
| `{base}/charts/{id}` | `{ "name"?: string, "tracks": [ Track ] }` |
| `{base}/search?q={word}&limit=30` | `{ "tracks": [ Track ] }` |
| `{base}/hot` | `{ "words": [ string ] }` — 热门搜索 (optional; omit or answer 404 for none) |
| `{base}/tracks/{id}` | `Track` — asked when a list entry has no `stream` |

```jsonc
// Chart
{ "id": "top", "name": "热歌榜", "desc": "每周更新", "cover": "https://.../top.jpg" }

// Track
{
  "id": "1001",          // string or number, required
  "title": "晴天",       // required
  "artist": "周杰伦",     // optional
  "album": "叶惠美",      // optional
  "duration": 269,       // seconds, optional
  "cover": "https://.../cover.jpg",     // optional image URL
  "stream": "https://.../song.mp3",     // optional audio URL (mp3/flac/m4a/ogg/wav/...)
  "lyrics": "[00:01.00]故事的小黄花\n..." // optional LRC text
}
```

- A list entry may leave `stream`, `cover`, `lyrics` and `duration` out: when
  the track is played the player calls `{base}/tracks/{id}` once and fills in
  whatever it still needs; if there is still no `stream`, the player shows
  `该音源没有提供播放地址`.
- `stream` and `cover` are downloaded with `shrike.http.fetch` (`save`) into
  the package cache and played with `shrike.phone.audio` / drawn with
  `shrike.ui.picture`.
- Refused hosts are reported on screen as
  `主机未放行：在 packages/shrike/shrike.ini 加 net = shrike-music:<host>`.

## Behaviour

- Keys: up / down move, accept chooses (player: pause / play), left goes back;
  on the root tabs left / right switch 推荐 / 搜索 / 音源.
- 搜索 has a built-in pinyin IME (letters compose pinyin, 1-9 / Space pick a
  candidate, a lone Shift tap switches 中 / 英).
- `music.nowPlaying` on the app bus: `{ id, source, title, artist, playing,
  phase, position, duration }` (published when it changes; `null` when
  nothing plays).
- `background: [audio]` — playback continues after leaving the app screen.
- Tile icon: `assets/icon.png` (`shrike.phone.app(..., { icon: "icon.png" })`).

The extension only holds the player. Whether a source may be used, and
whether the content it serves is licensed, is the responsibility of whoever
configures that source.
