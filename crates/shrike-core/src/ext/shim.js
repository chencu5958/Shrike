var shrike = (function () {
  var ticks = [];
  var apps = [];
  var cur = "";
  var lastActive = "";
  // shrike.onResume callbacks and the bus subscriptions: ext -> pattern -> [fn].
  var resumes = [];
  // `shrike.srk`: the manifest text it was built from and the object (rebuilt
  // only when the manifest changed: a module registered later shows up).
  var srkText = null;
  var srkMods = {};
  var busSubs = {};
  function busMatch(pattern, key) {
    if (pattern === key) return true;
    if (pattern.slice(-2) === ".*") {
      var prefix = pattern.slice(0, -1);
      return key.length > prefix.length && key.indexOf(prefix) === 0;
    }
    return false;
  }
  // Hand this extension its waiting bus events (called inside its tick / draw).
  function deliverBus() {
    var raw = __shrike_bus_take(cur);
    if (!raw || raw === "[]") return;
    var mine = busSubs[cur];
    if (!mine) return;
    var evs = JSON.parse(raw);
    for (var i = 0; i < evs.length; i++) {
      var ev = evs[i];
      for (var p in mine) {
        if (!busMatch(p, ev.key)) continue;
        var list = mine[p];
        for (var j = 0; j < list.length; j++) {
          try { list[j](ev.key, ev.value, ev.from); } catch (e) { __shrike_ext_error(cur, "bus", String(e)); }
        }
      }
    }
  }
  // Phone app keys: `shrike.phone.app(id, label, draw, options)`.
  // options.keys: omitted / true / "app" -> the app takes the phone's
  // navigation keys (arrows + Enter by default); false / "game" -> the phone's
  // own navigation is left alone (null here); an object replaces individual
  // bindings ({ up: "w", down: "s", ... }, a VK code, a key name, or false).
  var VK_BY_NAME = {
    up: 38, arrowup: 38, down: 40, arrowdown: 40, left: 37, arrowleft: 37,
    right: 39, arrowright: 39, enter: 13, return: 13, space: 32, spacebar: 32,
    esc: 27, escape: 27, backspace: 8, tab: 9, shift: 16, ctrl: 17, control: 17,
    alt: 18, backquote: 192, minus: 189, equal: 187, bracketleft: 219,
    bracketright: 221, backslash: 220, semicolon: 186, quote: 222, comma: 188,
    period: 190, slash: 191
  };
  for (var fk = 1; fk <= 12; fk++) VK_BY_NAME["f" + fk] = 111 + fk;
  var KEY_ACTIONS = ["up", "down", "left", "right", "accept", "back"];
  var DEFAULT_KEYS = [38, 40, 37, 39, 13, 0];

  function keyCode(spec) {
    if (spec === false || spec === null || spec === undefined) return 0;
    if (typeof spec === "number") {
      var n = Math.floor(spec);
      return (n > 0 && n < 256) ? n : 0;
    }
    var name = String(spec).toLowerCase();
    var hit = VK_BY_NAME[name];
    if (typeof hit === "number") return hit;
    if (name.length === 1) {
      var c = name.charCodeAt(0);
      if (c >= 97 && c <= 122) return c - 32;
      if (c >= 48 && c <= 57) return c;
    }
    return 0;
  }

  // HTTP: `shrike.http.fetch(url, options)` returns a Promise that settles on
  // a later tick (the requests run on Core's own thread). The options are
  // { method, headers, body, save, timeoutMs, onProgress }.
  var httpSeq = 0;
  var httpPending = [];
  function httpError(message, status) {
    var e = new Error(message);
    e.status = status || 0;
    return e;
  }
  // Advance the pending requests by one tick: call onProgress, settle the
  // finished ones. A saved body (`save`) reports where it went in `path`;
  // anything else carries its text.
  function httpStep() {
    if (!httpPending.length) return;
    for (var i = 0; i < httpPending.length; ) {
      var p = httpPending[i];
      var raw = __shrike_http_state(p.id);
      var st = raw ? JSON.parse(raw) : null;
      if (!st) {
        httpPending.splice(i, 1);
        settle(p, function () { p.reject(httpError("the request is gone", 0)); });
        continue;
      }
      if (st.state === "pending") {
        if (p.onProgress) {
          try { p.onProgress(st.size); } catch (e) { __shrike_log("http progress error: " + e); }
        }
        i++;
        continue;
      }
      httpPending.splice(i, 1);
      var body = "";
      if (st.state === "done") body = __shrike_http_text(p.id);
      __shrike_http_release(p.id);
      if (st.state === "done") {
        settle(p, function () {
          p.resolve({
            ok: !!st.ok,
            status: st.status,
            size: st.size,
            type: st.type || "",
            path: st.path || null,
            text: function () { return body; },
            json: function () { return JSON.parse(body); }
          });
        });
      } else {
        settle(p, function () { p.reject(httpError(st.error || ("HTTP " + st.status), st.status)); });
      }
    }
  }

  // Settle one request with its own extension current, so the promise
  // continuations it queues (`shrike.http.fetch` inside `.then`, usually) are
  // attributed to the extension that made the request, not to whichever
  // extension happens to be ticking when the job queue is drained.
  function settle(p, run) {
    var owner = p.ext || cur;
    var prev = cur;
    cur = owner;
    __shrike_ext_begin(owner);
    try {
      run();
      __shrike_jobs();
    } finally {
      __shrike_ext_end();
      cur = prev;
    }
  }

  // null: leave the phone's own navigation alone ("game"); an array of six
  // Win32 VK codes: take the phone's navigation keys with that map.
  function phoneKeyMap(options) {
    var spec = (options && typeof options === "object") ? options.keys : undefined;
    if (spec === false || spec === "game" || spec === "none") return null;
    var map = DEFAULT_KEYS.slice();
    if (spec && typeof spec === "object") {
      for (var i = 0; i < KEY_ACTIONS.length; i++) {
        if (spec[KEY_ACTIONS[i]] !== undefined) map[i] = keyCode(spec[KEY_ACTIONS[i]]);
      }
    }
    return map;
  }
  // `options.icon`: a picture file in the extension's assets folder for the
  // app's tile on the phone home grid (undefined: the host's own icon).
  function phoneIcon(options) {
    var spec = (options && typeof options === "object") ? options.icon : undefined;
    return (typeof spec === "string" && spec) ? spec : undefined;
  }
  return {
    log: function (m) { __shrike_log(String(m)); },
    // An event to the host: the host decides what to do with it; nothing in
    // the extension or in Core knows which host it is.
    host: {
      emit: function (n, p) { __shrike_host_emit(String(n), JSON.stringify(p === undefined ? null : p)); },
      // Open an http/https URL in the player's default browser; false when the
      // URL is not http(s) or the host cannot open a browser.
      openUrl: function (url) {
        return __shrike_host_open_url(String(url === undefined || url === null ? "" : url));
      }
    },
    toast: function (m, kind) {
      __shrike_toast(String(m), (kind === undefined || kind === null) ? "" : String(kind));
    },
    onTick: function (f) { ticks.push({ name: cur, fn: f }); },
    // True while the game's pause menu (ESC) is open and this extension is
    // paused with it (no `background` capability granted for what it does).
    paused: function () { return __shrike_paused(); },
    // Called when the pause menu closes and the extension is running again.
    onResume: function (f) { if (typeof f === "function") resumes.push(f); },
    now: function () { return __shrike_now(); },
    // The game the host is running (read-only): `language()` is the game's
    // current display language as a tag ("en", "zh-CN", "zh-TW", "ja", ...;
    // "en" when the host cannot tell). Read fresh on every call, so an app
    // can detect its language at load time or follow a switch.
    // `clock()` is the game's world clock, refreshed once per tick:
    // { hour, minute, second, day, month, year, weekday } — month is 1-based,
    // weekday 0 = Sunday. null when the host cannot tell.
    game: {
      language: function () { return __shrike_game_language(); },
      clock: function () {
        var s = __shrike_game_clock();
        return s ? JSON.parse(s) : null;
      }
    },
    profile: function (name, fn) {
      return function (dt) {
        __shrike_span_begin(String(name));
        try { return fn.call(this, dt); } finally { __shrike_span_end(); }
      };
    },
    spanBegin: function (name) { __shrike_span_begin(String(name)); },
    spanEnd: function () { __shrike_span_end(); },
    debug: {
      metric: function (section, name, value, unit) {
        __shrike_debug_metric(
          String(section),
          String(name),
          Number(value),
          (unit === undefined || unit === null) ? "" : String(unit)
        );
      },
      note: function (section, text) {
        __shrike_debug_note(String(section), String(text));
      }
    },
    ui: {
      rect: function (x, y, w, h, r, g, b, a, rounding) {
        __shrike_ui_rect([x, y, w, h, r, g, b, a, rounding || 0]);
      },
      rectOutline: function (x, y, w, h, r, g, b, a, rounding, thickness) {
        __shrike_ui_outline([x, y, w, h, r, g, b, a, rounding || 0, thickness || 1]);
      },
      line: function (x1, y1, x2, y2, r, g, b, a, thickness) {
        __shrike_ui_line([x1, y1, x2, y2, r, g, b, a, thickness || 1]);
      },
      gradient: function (x, y, w, h, r0, g0, b0, a0, r1, g1, b1, a1, dir, rounding) {
        __shrike_ui_gradient([x, y, w, h, r0, g0, b0, a0, r1, g1, b1, a1, dir || 0, rounding || 0]);
      },
      clip: function (x, y, w, h) {
        __shrike_ui_clip([x, y, w, h]);
      },
      unclip: function () { __shrike_ui_unclip(); },
      text: function (x, y, t, size, r, g, b, a, align, weight) {
        __shrike_ui_text([x, y, size, r, g, b, a, align || 0, weight || 0], String(t));
      },
      textMax: function (x, y, t, size, r, g, b, a, align, weight, maxWidth) {
        __shrike_ui_text_max([x, y, size, r, g, b, a, align || 0, weight || 0, maxWidth || 0], String(t));
      },
      // A whole frame of draw ops in one call: `nums` is a flat list of
      // numbers, each op starting with its code (see the binding
      // `__shrike_ui_batch` for the layout), `texts` the strings the text
      // ops need in order. Same result as the individual calls, one FFI call
      // and one lock instead of one per op.
      batch: function (nums, texts) {
        __shrike_ui_batch(nums, texts || []);
      },
      viewport: function () { return __shrike_ui_viewport(); },
      // A frame of an open video (`shrike.phone.video(id, file)`): the frame
      // for the current time is uploaded to the display only when it changes.
      videoFrame: function (id, x, y, w, h, a) {
        __shrike_ui_video_frame(String(id), x, y, w, h, (a === undefined || a === null) ? 1 : a);
      },
      // A picture file (png/jpg/... — an absolute path, a name in this
      // extension's assets, or a file in the package's textures/media): decoded
      // once per file change into the display's image list under `id`, then
      // drawn like a video frame. `maxSide` caps the decoded size (512 default).
      picture: function (id, file, x, y, w, h, a, maxSide) {
        return __shrike_ui_picture(String(id), String(file), [x, y, w, h,
          (a === undefined || a === null) ? 1 : a, Number(maxSide) || 0]) === true;
      },
      layout: function (json) { return __shrike_ui_layout(String(json)); },
      // The retained node tree: one batch of patches (see ui::tree::apply);
      // returns the ids of the nodes the batch created.
      patch: function (nums, texts) { return __shrike_ui_patch(nums, texts || []); },
      // The kit's layout path: a flat number list in, a flat number list
      // out (no JSON on either side); `{ok, n, t}` or `{ok: false, error}`.
      layoutFlat: function (nums, texts) {
        var n = __shrike_ui_layout_flat(nums, texts);
        if (n.length === 1 && n[0] < 0) return { ok: false, error: __shrike_ui_layout_error() };
        return { ok: true, n: n, t: __shrike_ui_layout_lines() };
      },
      measureText: function (t, size, weight) { return __shrike_ui_measure(String(t), Number(size), Number(weight) || 0); }
    },
    phone: {
      tileTapped: function () { return __shrike_phone_tile_tapped(); },
      isOpen: function () { return __shrike_phone_live(); },
      screenRect: function () { return __shrike_phone_rect(); },
      screenPixels: function () {
        var r = __shrike_phone_rect();
        var v = __shrike_ui_viewport();
        return [
          Math.round(r[0] * v[0]),
          Math.round(r[1] * v[1]),
          Math.round(r[2] * v[0]),
          Math.round(r[3] * v[1])
        ];
      },
      // The phone display's size in pixels (the drawing area of `app`).
      size: function () { return __shrike_phone_size(); },
      // Navigation keys pressed since the last tick, as names ("up", "down",
      // "left", "right", "accept", "back"). The host takes these from the
      // game's own phone navigation while an app screen is up.
      keys: function () { return __shrike_phone_keys(); },
      // Characters typed on the keyboard since the last call: printable ASCII
      // (Shift gives capitals and symbols) plus "\b" for Backspace. Letters and
      // digits never steal the phone's navigation keys (those are arrows +
      // Enter), so an app can read both.
      text: function () { return __shrike_phone_text(); },
      // The app has a text field focused: Backspace edits it and the phone's
      // Back event no longer closes the app screen (the app leaves the field
      // itself, e.g. with the left key). Call it every draw while focused.
      textFocus: function (on) { __shrike_phone_text_focus(!!on); },
      // Video: a clip from this extension's assets folder (`assets/<file>`):
      // `.mp4` (full colour, Media Foundation) or `.bin` (1-bit BAF1 frames).
      // Playback starts at once and loops. Returns a handle, or null when the
      // file cannot be opened.
      video: function (id, file) {
        var sid = String(id);
        var text = __shrike_phone_video(cur, sid, String(file));
        if (!text) return null;
        var info = JSON.parse(text);
        return {
          id: sid,
          width: info.width,
          height: info.height,
          count: info.count,
          fps: info.fps,
          duration: info.duration,
          state: function () {
            var t = __shrike_phone_video_state(sid);
            return t ? JSON.parse(t) : null;
          },
          play: function () { __shrike_phone_video_control(sid, "play", 0); },
          pause: function () { __shrike_phone_video_control(sid, "pause", 0); },
          toggle: function () { __shrike_phone_video_control(sid, "toggle", 0); },
          seek: function (frame) { __shrike_phone_video_control(sid, "seek", Number(frame) || 0); },
          close: function () { __shrike_phone_video_control(sid, "close", 0); }
        };
      },
      // Audio: a song from this extension's assets folder (mp3/wav/mp4) played
      // through the default output device. Returns a handle, or null when the
      // file cannot be opened.
      audio: function (id, file) {
        var sid = String(id);
        // The extension that called: every extension has its own track.
        var ext = cur;
        var text = __shrike_phone_audio(ext, sid, String(file));
        if (!text) return null;
        var info = JSON.parse(text);
        return {
          id: sid,
          duration: info.duration,
          state: function () {
            var t = __shrike_phone_audio_state(ext, sid);
            return t ? JSON.parse(t) : null;
          },
          // Spectrum bands (0..1) of the open file, for audio visualizers.
          bands: function (count) {
            var t = __shrike_phone_audio_bands(ext, sid, Number(count) || 16);
            return t ? JSON.parse(t) : [];
          },
          play: function () { __shrike_phone_audio_control(ext, sid, "play", 0); },
          pause: function () { __shrike_phone_audio_control(ext, sid, "pause", 0); },
          toggle: function () { __shrike_phone_audio_control(ext, sid, "toggle", 0); },
          seek: function (seconds) { __shrike_phone_audio_control(ext, sid, "seek", Number(seconds) || 0); },
          stop: function () { __shrike_phone_audio_control(ext, sid, "stop", 0); },
          close: function () { __shrike_phone_audio_control(ext, sid, "close", 0); },
          // Route this track into the game's own radio (the wave player
          // hook) instead of the default output device: the game then plays
          // it with the radio's own volume/spatial mix. `false` restores the
          // device output. `title` / `artist` are what the radio wheel's
          // song and artist lines should read while it plays.
          // Returns { ok, radio, error?, status? }.
          radio: function (on, title, artist) {
            var t = __shrike_phone_audio_radio(ext, sid, on ? 1 : 0, title || "", artist || "");
            return t ? JSON.parse(t) : null;
          },
          // Current radio-injection status without changing anything.
          radioStatus: function () {
            var t = __shrike_phone_audio_radio(ext, sid, 2);
            return t ? JSON.parse(t) : null;
          }
        };
      },
      // Register an app: a tile `label` on the phone home grid plus `draw(w, h, taps)`,
      // called every tick with the display size and the tile launches since the last
      // tick. Inside `draw` the ordinary shrike.ui.* calls go to the phone display
      // instead of the overlay. Returning without drawing closes the screen.
      // Close the active app's screen: back to the phone home.
      close: function () { __shrike_phone_close(); },
      app: function (id, label, draw, options) {
        var sid = String(id);
        var text = (label === undefined || label === null) ? "" : String(label);
        apps.push({ id: sid, label: text, draw: draw, ext: cur });
        __shrike_phone_app(sid, text, phoneKeyMap(options), phoneIcon(options));
      }
    },
    // SRK modules: native capabilities the host adapter registered with Core
    // (a game engine, a device, ...). This namespace is the only place a
    // module's API can live — `shrike.srk.<id>.<fn>` — and it holds exactly
    // the functions each module declared; Core checks every call against the
    // permissions the module declared. Nothing else of a module is reachable.
    get srk() {
      var text;
      try { text = __shrike_srk_modules(); } catch (e) { text = "[]"; }
      if (text !== srkText) {
        srkText = text;
        srkMods = {};
        var list;
        try { list = JSON.parse(text); } catch (e) { list = []; }
        for (var i = 0; i < list.length; i++) {
          var m = list[i];
          var api = {};
          for (var j = 0; j < m.functions.length; j++) {
            (function (id, fn) {
              api[fn] = function () {
                var args = [];
                for (var k = 0; k < arguments.length; k++) args.push(arguments[k]);
                var r = __shrike_srk_call(id, fn, JSON.stringify(args));
                if (r === "" || r === undefined || r === null) return undefined;
                try { return JSON.parse(r); } catch (e) { return r; }
              };
            })(m.id, m.functions[j]);
          }
          srkMods[m.id] = api;
        }
      }
      return srkMods;
    },
    // HTTP: `fetch(url, options)` resolves on a later tick with
    // { ok, status, size, type, path, text(), json() }; a network failure or
    // timeout rejects with an Error whose `status` is the HTTP status (0 when
    // there was none). Options: { method, headers, body, save, timeoutMs,
    // onProgress }. `save: "name"` streams the body to
    // <package>/textures/media/cache/<name> and `path` says where it went;
    // `onProgress(bytes)` is called every tick while the body arrives.
    http: {
      fetch: function (url, options) {
        var o = options || {};
        // Unique across extensions (one JS context hosts all of them).
        var id = (cur || "?") + ":fetch" + (++httpSeq);
        var body = (o.body === undefined || o.body === null) ? "" : String(o.body);
        var method = o.method ? String(o.method) : (body !== "" ? "POST" : "GET");
        var err = __shrike_http_request(id, JSON.stringify({
          url: String(url === undefined || url === null ? "" : url),
          method: method,
          headers: o.headers || {},
          body: body,
          save: o.save ? String(o.save) : "",
          timeoutMs: Number(o.timeoutMs) || 0
        }));
        if (err) return Promise.reject(httpError(err, 0));
        return new Promise(function (resolve, reject) {
          httpPending.push({
            id: id,
            ext: cur,
            resolve: resolve,
            reject: reject,
            onProgress: typeof o.onProgress === "function" ? o.onProgress : null
          });
        });
      }
    },
    // Persistent storage: `shrike.storage.plain` (a readable JSON file) and
    // `shrike.storage.secure` (Windows DPAPI, current user; the manifest must
    // say "storage": {"secure": true}). Values are JSON: `set(key, value)`
    // takes anything JSON can hold, `get(key)` returns it (null when unset).
    storage: (function () {
      function call(op, secure, key, value) {
        var raw = __shrike_storage(
          op,
          !!secure,
          key === undefined || key === null ? "" : String(key),
          value === undefined ? "" : String(value));
        var r = JSON.parse(raw);
        if (!r.ok) throw new Error(r.error);
        return r.value;
      }
      function area(secure) {
        return {
          get: function (key) { return call("get", secure, key); },
          set: function (key, value) {
            call("set", secure, key, JSON.stringify(value === undefined ? null : value));
            return true;
          },
          remove: function (key) { return !!call("remove", secure, key); },
          keys: function () { return call("keys", secure) || []; },
          clear: function () { call("clear", secure); }
        };
      }
      return { plain: area(false), secure: area(true) };
    })(),
    // Animations: the native library of Core (`crates/shrike-core/src/anim.rs`,
    // `__shrike_anim_*`). Curves, timing, delay / loop / alternate, keyed
    // transitions, stagger and sequences all run there; this object only
    // shapes the result and calls the JS callbacks. `ease` takes a curve name
    // ("linear", "outCubic", "inOutSine", "outBack", ...).
    anim: (function () {
      var EASE_NAMES = "linear inQuad outQuad inOutQuad inCubic outCubic inOutCubic inQuart outQuart inOutQuart inQuint outQuint inOutQuint inSine outSine inOutSine inExpo outExpo inOutExpo inCirc outCirc inOutCirc inBack outBack inOutBack inElastic outElastic inOutElastic inBounce outBounce inOutBounce".split(" ");
      function loopCount(loop) {
        if (loop === true) return -1; // forever
        if (loop === false || loop === undefined || loop === null) return 0;
        return Math.max(0, Math.floor(Number(loop) || 0));
      }
      function optsJson(o) {
        o = o || {};
        return JSON.stringify({
          from: Number(o.from) || 0,
          each: o.each === undefined ? 60 : Number(o.each) || 0,
          duration: Math.max(1, Number(o.duration) || 300),
          delay: Math.max(0, Number(o.delay) || 0),
          ease: typeof o.ease === "string" && o.ease ? o.ease : "outCubic",
          loops: loopCount(o.loop),
          alternate: !!o.alternate
        });
      }
      function tween(id, opts) {
        var o = opts || {};
        var onUpdate = typeof o.onUpdate === "function" ? o.onUpdate : null;
        var onComplete = typeof o.onComplete === "function" ? o.onComplete : null;
        var prev = __shrike_anim_value(id);
        var paused = false;
        var tw = {
          id: id,
          tick: function (dtMs) {
            if (__shrike_anim_done(id)) return __shrike_anim_value(id);
            var v = __shrike_anim_tick(id, dtMs === undefined ? -1 : Math.max(0, dtMs));
            var end = __shrike_anim_done(id);
            if (v !== prev || end) {
              prev = v;
              if (onUpdate) onUpdate(v, __shrike_anim_t(id));
            }
            if (end && onComplete) {
              var cb = onComplete;
              onComplete = null;
              cb();
            }
            return v;
          },
          seek: function (t) {
            if (__shrike_anim_done(id)) return tw;
            __shrike_anim_seek(id, Math.min(1, Math.max(0, t)));
            prev = __shrike_anim_value(id);
            if (onUpdate) onUpdate(prev, __shrike_anim_t(id));
            return tw;
          },
          restart: function () {
            __shrike_anim_restart(id);
            prev = __shrike_anim_value(id);
            return tw;
          },
          cancel: function () {
            onComplete = null;
            __shrike_anim_cancel(id);
          }
        };
        Object.defineProperty(tw, "value", { get: function () { return __shrike_anim_value(id); } });
        Object.defineProperty(tw, "t", { get: function () { return __shrike_anim_t(id); } });
        Object.defineProperty(tw, "done", { get: function () { return __shrike_anim_done(id); } });
        Object.defineProperty(tw, "paused", {
          get: function () { return paused; },
          set: function (p) { paused = !!p; __shrike_anim_pause(id, paused); }
        });
        return tw;
      }
      return {
        animate: function (from, to, o) {
          o = o || {};
          var id = __shrike_anim_new(
            Number(from) || 0, Number(to) || 0,
            Math.max(1, o.duration === undefined ? 300 : Number(o.duration) || 0),
            Math.max(0, Number(o.delay) || 0),
            typeof o.ease === "string" && o.ease ? o.ease : "outCubic",
            loopCount(o.loop), !!o.alternate);
          return tween(id, o);
        },
        to: function (key, to, o) {
          return tween(__shrike_anim_to(String(key), Number(to) || 0, optsJson(o)), o);
        },
        forget: function (key) {
          __shrike_anim_forget(key === undefined || key === null ? "" : String(key));
        },
        stagger: function (from, to, count, o) {
          var ids = __shrike_anim_stagger(Number(from) || 0, Number(to) || 0, Number(count) || 0, optsJson(o));
          if (!ids) return [];
          var parts = ids.split(",");
          var out = [];
          for (var i = 0; i < parts.length; i++) out.push(tween(Number(parts[i]), o));
          return out;
        },
        sequence: function (tweens) {
          var ids = [];
          for (var i = 0; i < tweens.length; i++) ids.push(tweens[i].id);
          var seq = __shrike_anim_seq_new(ids.join(","));
          var tl = {
            tick: function (dtMs) {
              __shrike_anim_seq_tick(seq, dtMs === undefined ? -1 : Math.max(0, dtMs));
            },
            cancel: function () { __shrike_anim_seq_cancel(seq); }
          };
          Object.defineProperty(tl, "done", { get: function () { return __shrike_anim_seq_done(seq); } });
          return tl;
        },
        ease: function (name, t) {
          if (EASE_NAMES.indexOf(String(name)) < 0) throw new TypeError("unknown easing: " + name);
          return __shrike_anim_ease(String(name), t);
        }
      };
    })(),
    // The app bus: opt-in only. `publish(key, value)` keeps the latest value
    // for others to `get(key)`; `emit(key, value)` sends a one-shot event to
    // the extensions that `on(pattern, fn)` subscribed to. Only the keys the
    // manifest lists under "bus" are allowed (publish keys under the
    // extension's own namespace); a value nobody publishes simply is not there.
    bus: {
      publish: function (key, value) {
        var err = __shrike_bus_publish(cur, String(key), JSON.stringify(value === undefined ? null : value));
        if (err) { __shrike_log("bus: " + err); return false; }
        return true;
      },
      emit: function (key, value) {
        var err = __shrike_bus_emit(cur, String(key), JSON.stringify(value === undefined ? null : value));
        if (err) { __shrike_log("bus: " + err); return false; }
        return true;
      },
      get: function (key) {
        var text = __shrike_bus_get(cur, String(key));
        return text ? JSON.parse(text) : null;
      },
      on: function (pattern, fn) {
        if (typeof fn !== "function") return function () {};
        var p = String(pattern);
        var err = __shrike_bus_subscribe(cur, p);
        if (err) { __shrike_log("bus: " + err); return function () {}; }
        var mine = busSubs[cur] || (busSubs[cur] = {});
        (mine[p] || (mine[p] = [])).push(fn);
        return function () {
          var list = mine[p];
          if (!list) return;
          var i = list.indexOf(fn);
          if (i >= 0) list.splice(i, 1);
          if (!list.length) { delete mine[p]; __shrike_bus_unsubscribe(cur, p); }
        };
      }
    },
    _enter: function (name) { cur = name; },
    _count: function () { return ticks.length; },
    _tick: function (dt) {
      httpStep();
      for (var i = 0; i < ticks.length; i++) {
        var t = ticks[i];
        // Paused with the game's menu open and no background capability: idle.
        if (!__shrike_ext_runs(t.name)) continue;
        // Degraded (failed too many times in a row): skipped until reloaded.
        if (__shrike_ext_degraded(t.name)) continue;
        var prev = cur;
        cur = t.name;
        __shrike_ext_begin(t.name);
        try {
          deliverBus();
          t.fn(dt);
          // Promise continuations run while this extension is current.
          __shrike_jobs();
          __shrike_ext_ok(t.name);
        } catch (e) { __shrike_ext_error(t.name, "tick", String(e)); } finally { __shrike_ext_end(); cur = prev; }
      }
    },
    _phoneTick: function () {
      // Only the app whose screen is up draws (the phone's active app). Its
      // callback gets the launches since the last tick and `opened` (true on
      // the first tick of this opening). Drawing nothing closes the screen
      // and returns to the phone home.
      var size = __shrike_phone_size();
      var active = __shrike_phone_active();
      if (active === "") { lastActive = ""; return; }
      var opened = active !== lastActive;
      lastActive = active;
      for (var i = 0; i < apps.length; i++) {
        var a = apps[i];
        if (a.id !== active) continue;
        // Paused with the menu open: keep the last frame on the glass and do
        // not call draw (so the screen stays "live" as it was).
        if (!__shrike_ext_runs(a.ext || "")) return;
        // Failed its draw too many times in a row: the app is out of service
        // until its extension is reloaded; the screen goes back to home.
        if (__shrike_ext_degraded(a.ext || "")) {
          // Out of service until its extension is reloaded: the app is not
          // called again, and the screen stays up with an empty frame so Core
          // draws the failure card in its place.
          return;
        }
        var taps = __shrike_phone_taps(a.id);
        var before = __shrike_phone_ops();
        var prev = cur;
        cur = a.ext || prev;
        __shrike_ext_begin("phone:" + a.id);
        var failed = false;
        try {
          deliverBus();
          if (typeof a.draw === "function") a.draw(size[0], size[1], taps, opened);
          __shrike_jobs();
          __shrike_ext_ok(a.ext || "");
        } catch (e) {
          // Isolated to this app: the other apps and Core carry on. Core puts
          // the last good frame back on the glass (no half-drawn screen).
          failed = true;
          __shrike_ext_error(a.ext || "", "draw", "phone app " + a.id + " error: " + String(e));
        } finally { __shrike_ext_end(); cur = prev; }
        if (failed) {
          // Try again next tick as a fresh opening (opened = true).
          lastActive = "";
        } else if (__shrike_phone_ops() === before) {
          __shrike_phone_done(a.id);
          lastActive = "";
        }
      }
    },
    _resumed: function () {
      for (var i = 0; i < resumes.length; i++) {
        try { resumes[i](); __shrike_jobs(); } catch (e) { __shrike_log("onResume error: " + e); }
      }
    }
  };
})();
