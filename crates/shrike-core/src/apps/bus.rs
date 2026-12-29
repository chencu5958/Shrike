//! The app data bus: value slots, one-shot events, subscriptions, the event
//! log for external pollers and the rules for the outside world (the host
//! side's plugins / scripts): read the whitelisted topics, write only the
//! host prefix (`vise.*` on the VISE bridge).

use super::*;

impl Apps {
    // -- bus --------------------------------------------------------------

    /// Publish the latest value of `key`. Only declared keys, only JSON up to
    /// [`BUS_VALUE_MAX`] bytes. Publishing the same key again replaces it.
    pub fn publish(&self, ext: &str, key: &str, json: &str) -> Result<(), String> {
        let caps = self.caps(ext);
        if !caps.may_publish(key) {
            return Err(format!(
                "bus: \"{key}\" is not in this extension's bus.publish"
            ));
        }
        self.publish_internal(ext, key, json)
    }

    /// Store a slot value without a capability check (Core's own topics and
    /// the external bridge, which has its own topic rules).
    pub fn publish_internal(&self, from: &str, key: &str, json: &str) -> Result<(), String> {
        if json.len() > BUS_VALUE_MAX {
            return Err(format!(
                "bus: the value of \"{key}\" is {} bytes (limit {BUS_VALUE_MAX})",
                json.len()
            ));
        }
        let mut bus = self.bus.lock().unwrap_or_else(|e| e.into_inner());
        bus.slots.insert(
            key.to_string(),
            Slot {
                from: from.to_string(),
                json: json.to_string(),
                at: now_ms(),
            },
        );
        Ok(())
    }

    /// Send a one-shot event `key` to every other extension that subscribed
    /// to a matching pattern. The emitter does not receive its own event.
    pub fn emit(&self, ext: &str, key: &str, json: &str) -> Result<(), String> {
        let caps = self.caps(ext);
        if !caps.may_publish(key) {
            return Err(format!(
                "bus: \"{key}\" is not in this extension's bus.publish"
            ));
        }
        self.emit_internal(ext, key, json)
    }

    /// Emit without a capability check (Core's own topics, the external
    /// bridge): logs the event for external pollers and queues it for the
    /// extensions whose `bus.subscribe` matches, the emitter excepted.
    pub fn emit_internal(&self, from: &str, key: &str, json: &str) -> Result<(), String> {
        if json.len() > BUS_VALUE_MAX {
            return Err(format!(
                "bus: the value of \"{key}\" is {} bytes (limit {BUS_VALUE_MAX})",
                json.len()
            ));
        }
        let mut bus = self.bus.lock().unwrap_or_else(|e| e.into_inner());
        bus.seq += 1;
        let seq = bus.seq;
        if bus.log.len() >= BUS_LOG_MAX {
            bus.log.remove(0);
        }
        bus.log.push(Logged {
            seq,
            key: key.to_string(),
            from: from.to_string(),
            json: json.to_string(),
        });
        let mut to: Vec<String> = Vec::new();
        for (pattern, ids) in bus.subs.iter() {
            if !pattern_matches(pattern, key) {
                continue;
            }
            for id in ids {
                if id != from && !to.contains(id) {
                    to.push(id.clone());
                }
            }
        }
        if !to.is_empty() {
            if bus.events.len() >= BUS_EVENTS_MAX {
                bus.events.remove(0);
            }
            bus.events.push(Event {
                key: key.to_string(),
                from: from.to_string(),
                json: json.to_string(),
                to,
            });
        }
        Ok(())
    }

    // -- external bridge (the host side) -----------------------------------
    //
    // The world outside Shrike is one more, restricted participant of the
    // same bus: it may read the whitelisted topics (`EXTERNAL_READ` plus the
    // extensions' `bus.expose`) and write only its own `vise.*` prefix. It
    // never sees the bus itself, and the value rules are the same.

    /// True when the outside world may read `key`.
    pub fn external_may_read(&self, key: &str) -> bool {
        if EXTERNAL_READ.iter().any(|p| pattern_matches(p, key)) {
            return true;
        }
        self.caps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .any(|c| c.expose.iter().any(|p| pattern_matches(p, key)))
    }

    /// True when the outside world may write `key` (`vise.*` only).
    pub fn external_may_write(key: &str) -> bool {
        key.starts_with(EXTERNAL_WRITE_PREFIX) && key.len() > EXTERNAL_WRITE_PREFIX.len()
    }

    /// External `get`: the same JSON as [`Apps::get`], for whitelisted topics.
    pub fn get_external(&self, key: &str) -> Option<String> {
        if !self.external_may_read(key) {
            return None;
        }
        let bus = self.bus.lock().unwrap_or_else(|e| e.into_inner());
        bus.slots.get(key).map(|s| {
            format!(
                "{{\"from\":{},\"at\":{},\"value\":{}}}",
                json_string(&s.from),
                s.at,
                s.json
            )
        })
    }

    /// External `publish` (only `vise.*`).
    pub fn publish_external(&self, key: &str, json: &str) -> Result<(), String> {
        if !Self::external_may_write(key) {
            return Err(format!(
                "bus: the outside world may only write {EXTERNAL_WRITE_PREFIX}* topics (got \"{key}\")"
            ));
        }
        self.publish_internal("host", key, json)
    }

    /// External `emit` (only `vise.*`).
    pub fn emit_external(&self, key: &str, json: &str) -> Result<(), String> {
        if !Self::external_may_write(key) {
            return Err(format!(
                "bus: the outside world may only write {EXTERNAL_WRITE_PREFIX}* topics (got \"{key}\")"
            ));
        }
        self.emit_internal("host", key, json)
    }

    /// The cursor of the event log right now: pass it to [`Apps::poll_external`]
    /// to receive only what is emitted from now on.
    pub fn cursor(&self) -> u64 {
        self.bus.lock().unwrap_or_else(|e| e.into_inner()).seq
    }

    /// Events with `seq > cursor` that the outside world may read, as a JSON
    /// array of `{seq, key, from, value}`; also returns the new cursor.
    pub fn poll_external(&self, cursor: u64) -> (u64, String) {
        let bus = self.bus.lock().unwrap_or_else(|e| e.into_inner());
        let now = bus.seq;
        let mut out: Vec<String> = Vec::new();
        for ev in &bus.log {
            if ev.seq <= cursor || !self.external_may_read(&ev.key) {
                continue;
            }
            out.push(format!(
                "{{\"seq\":{},\"key\":{},\"from\":{},\"value\":{}}}",
                ev.seq,
                json_string(&ev.key),
                json_string(&ev.from),
                ev.json
            ));
        }
        (now, format!("[{}]", out.join(",")))
    }

    /// `{"from":..,"at":..,"value":..}` for `key`, or None when nothing is
    /// published or `ext` may not read it.
    pub fn get(&self, ext: &str, key: &str) -> Option<String> {
        if !self.caps(ext).may_read(key) {
            return None;
        }
        let bus = self.bus.lock().unwrap_or_else(|e| e.into_inner());
        bus.slots.get(key).map(|s| {
            format!(
                "{{\"from\":{},\"at\":{},\"value\":{}}}",
                json_string(&s.from),
                s.at,
                s.json
            )
        })
    }

    /// Register `ext`'s interest in `pattern` (must be in its bus.subscribe).
    pub fn subscribe(&self, ext: &str, pattern: &str) -> Result<(), String> {
        if !self.caps(ext).subscribe.iter().any(|p| p == pattern) {
            return Err(format!(
                "bus: \"{pattern}\" is not in this extension's bus.subscribe"
            ));
        }
        let mut bus = self.bus.lock().unwrap_or_else(|e| e.into_inner());
        let ids = bus.subs.entry(pattern.to_string()).or_default();
        if !ids.iter().any(|id| id == ext) {
            ids.push(ext.to_string());
        }
        Ok(())
    }

    pub fn unsubscribe(&self, ext: &str, pattern: &str) {
        let mut bus = self.bus.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ids) = bus.subs.get_mut(pattern) {
            ids.retain(|id| id != ext);
            if ids.is_empty() {
                bus.subs.remove(pattern);
            }
        }
    }

    /// The events waiting for `ext` as a JSON array of `{key,from,value}`,
    /// drained.
    pub fn take(&self, ext: &str) -> String {
        let mut bus = self.bus.lock().unwrap_or_else(|e| e.into_inner());
        let mut out: Vec<String> = Vec::new();
        let mut rest: Vec<Event> = Vec::new();
        for ev in bus.events.drain(..) {
            if ev.to.iter().any(|t| t == ext) {
                out.push(format!(
                    "{{\"key\":{},\"from\":{},\"value\":{}}}",
                    json_string(&ev.key),
                    json_string(&ev.from),
                    ev.json
                ));
            } else {
                rest.push(ev);
            }
        }
        bus.events = rest;
        format!("[{}]", out.join(","))
    }
}
