local D = {}
-- Doors the crews walk through, read straight out of the game's door table
-- instead of through VISE::_DOOR_* natives.
--
-- Why: every VISE::_DOOR_* call is a guarded walk of the 1250-door table and
-- costs 3-10 ms on this machine. Building the same cache through them needed
-- ~2500 calls (12-39 ms a frame for over a minute, "perf: doors" in the log),
-- and VISE::_DOOR_FIND_NEAREST - which looks like the short answer - resolves
-- every door per call: 0.8-1.8 s in one frame, measured, never again.
--
-- Offsets are the ones VISE itself verifies (core/include/vise/door_natives.hpp,
-- game_scarlett_master.exe 1.0.2.1):
--   table header  RVA 0x07C22880 : u32 group_count, u32 door_count, uptr groups
--   group         0x110 bytes    : 16 control bytes + 16 x { u64 id, uptr record }
--   occupied slot                 : (ctrl & 0x80) == 0 and ctrl == (id & 0x7F)
--   door record   +0x10 id, +0x2C u32 object handle (0x1FFFF = not streamed),
--                 +0x34 u32 flags, +0xEA u16 open ratio, +0xEE u16 target ratio
--   object pool   RVA 0x0ABBE2E8 : uptr storage, u32 stride, u32 capacity
--   entity slot   +0x70 f32 x/y/z, +0x7C u32 sector (i16 x, i16 y, 32 m sectors)
-- vise.memory.read is a guarded read (nil on a bad address), so a wrong offset
-- costs a failed read, not a crash.
local C = require("@/core")
local call = C.call
local log = C.log

local DOOR_TABLE_RVA = 0x07C22880
local OBJ_POOL_RVA = 0x0ABBE2E8
local GROUP_SIZE = 0x110
local SLOTS_PER_GROUP = 16
local SECTOR_M = 32.0

local RESCAN_S = 30.0 -- same area request dedupe window
local NEAR_JOB_M = 12.0
local QUEUE_MAX = 8
local SNAPSHOT_RETRY_S = 5.0
local JOB_TIMEOUT_S = 30.0
local READS_PER_TICK = 24 -- memory reads a tick (each is microseconds)
local OPEN_CALLS_PER_TICK = 2 -- the two game natives that force one door
local DOOR_LOCKED = 0x00000001
local DOOR_BROKEN_MASK = 0x00280000
local DOOR_BROKEN_VALUE = 0x00080000
local DOOR_HARD_LOCKED = 0x01000001

type Door = {
	id: any,
	rec: number,
	x: number,
	y: number,
	z: number,
	flags: number,
	open: number,
	target: number,
	opened: boolean?,
	forced_at: number?,
	attempts: number?,
}

local ok_mem: boolean? = nil
local base = 0.0
local groups_addr = 0.0
local group_count = 0
local pool_storage = 0.0
local pool_stride = 0
local pool_cap = 0

local phase = "init" -- init -> groups -> doors -> done
local gi = 0
local list: { { id: any, rec: number } } = {}
local li = 0
local doors: { [any]: Door } = {}
local door_list: { Door } = {}
local opened_ids: { [any]: boolean } = {}
local force_logged = false
local empty_logged = false
local group_sample_logged = false
local walk_count_logged = false
local pending: { Door } = {}
local open_ok = 0
local open_fail = 0
local open_gone = 0
local queue: { { x: number, y: number, z: number, r: number } } = {}
local job_at: { [string]: number } = {}
local active: any = nil
local calls = 0
local reads = 0
local snapshot_at = -99.0

-- A u64 return comes back from vise.native.call as an 18-character hex string
-- ("0x00007FF6A1B2C3D4"), not a number: reading it as a number silently failed
-- and the whole memory path was switched off ("the game image base is not
-- available" in the log).
local function num(v: any): number?
	if type(v) == "number" then return v end
	if type(v) ~= "string" then return nil end
	local hex = v
	if hex:sub(1, 2) == "0x" or hex:sub(1, 2) == "0X" then hex = hex:sub(3) end
	local n = tonumber(hex, 16)
	return n
end

-- Luau's buffer library stops at 32 bits: there is no buffer.readu64, and
-- calling one is what killed the tick ("doors.luau:147: attempt to call a nil
-- value") and with it the whole mod - the Shrike app never registered, while
-- the 911 tile from the earlier load stayed on the phone. A u64 is two u32
-- words, little endian.
local function u64(buf: any, off: number): number
	return buffer.readu32(buf, off) + buffer.readu32(buf, off + 4) * 4294967296.0
end

local function mem(addr: number, size: number): any
	local ok, buf = pcall(vise.memory.read, addr, size)
	if not ok then return nil end
	if buf == nil or buffer.len(buf) < size then return nil end
	return buf
end

-- IEEE binary16, the door ratios are stored as half floats.
local function half(h: number): number
	local sign = if bit32.band(h, 0x8000) ~= 0 then -1.0 else 1.0
	local exp = bit32.band(bit32.rshift(h, 10), 0x1F)
	local frac = bit32.band(h, 0x3FF)
	if exp == 0 then return sign * frac * 2.0 ^ -24 end
	if exp == 31 then return 0.0 end
	return sign * (1.0 + frac / 1024.0) * 2.0 ^ (exp - 15)
end

local function i16(v: number): number
	local s = bit32.band(v, 0xFFFF)
	if s >= 0x8000 then return s - 0x10000 end
	return s
end

local function mem_init(now: number): boolean
	if type(vise.memory) ~= "table" or type(vise.memory.read) ~= "function" then
		log("doors: vise.memory.read is missing - Shrike needs VISE 1.1.0 or newer, forcing doors is off")
		return false
	end
	-- By name, then by hash: the name table of a build that did not register the
	-- clothing natives would not know it, but the hash is stable.
	local ok, b = call("VISE::_GAME_IMAGE_BASE", "->u64")
	local base_n = if ok then num(b) else nil
	if base_n == nil then
		local ok2, b2 = call("0x5649534547424153", "->u64")
		if ok2 then base_n = num(b2) end
	end
	if base_n == nil or base_n < 0x10000 then
		log(string.format("doors: the game image base is not available (%s), forcing doors is off",
			tostring(b)))
		return false
	end
	base = base_n
	local hdr = mem(base + DOOR_TABLE_RVA, 16)
	if hdr == nil then
		log("doors: the door table header did not read, forcing doors is off")
		return false
	end
	group_count = buffer.readu32(hdr, 0)
	local door_count = buffer.readu32(hdr, 4)
	groups_addr = u64(hdr, 8)
	local pow2 = group_count > 0 and bit32.band(group_count, group_count - 1) == 0
	if not pow2 or group_count > 16384 or door_count == 0 or door_count > 16384 or groups_addr < 0x10000 then
		log(string.format("doors: the door table header looks wrong (groups %d, doors %d), forcing doors is off",
			group_count, door_count))
		return false
	end
	-- Two levels: the RVA holds a pointer to the pool object, and the pool
	-- header starts at that pointer (read_pool_header_with_reader does the same).
	local pp = mem(base + OBJ_POOL_RVA, 8)
	if pp == nil then
		log("doors: the object pool pointer did not read, forcing doors is off")
		return false
	end
	local pool_ptr = u64(pp, 0)
	if pool_ptr < 0x10000 then
		log("doors: the object pool pointer is empty, forcing doors is off")
		return false
	end
	local ph = mem(pool_ptr, 0x38)
	if ph == nil then
		log("doors: the object pool header did not read, forcing doors is off")
		return false
	end
	pool_storage = u64(ph, 0)
	pool_stride = buffer.readu32(ph, 8)
	pool_cap = buffer.readu32(ph, 12)
	local pool_slots = u64(ph, 0x28)
	local pool_mask = buffer.readu32(ph, 0x30)
	if pool_storage < 0x10000 or pool_slots < 0x10000 or pool_mask == 0
		or pool_stride < 0x80 or pool_stride > 0x4000
		or pool_cap == 0 or pool_cap > 65536 then
		log(string.format("doors: the object pool header looks wrong (storage 0x%X, stride %d, cap %d, mask 0x%X), forcing doors is off",
			pool_storage, pool_stride, pool_cap, pool_mask))
		return false
	end
	snapshot_at = now
	log(string.format("doors: reading the game door table directly (%d groups, %d doors)", group_count, door_count))
	return true
end

-- One step of the table walk. Groups first (16 doors each), then one record and
-- one entity slot per door. Each read is microseconds, so 24 of them a tick
-- finishes the 1250 doors in about a second of frames instead of 2500 natives.
local function mem_step(now: number)
	while reads < READS_PER_TICK do
		if phase == "groups" then
			if gi >= group_count then
				phase = "doors"
				if not walk_count_logged then
					walk_count_logged = true
					log(string.format("doors: %d record(s) extracted from %d group(s)", #list, group_count))
				end
				return
			end
			local g = mem(groups_addr + gi * GROUP_SIZE, GROUP_SIZE)
			reads += 1
			gi += 1
			-- One sample of group 0: the walk can end with zero records either
			-- because every group read failed (groups_addr wrong) or because the
			-- occupied-slot test never matches (ctrl/offsets wrong) - the sample
			-- tells them apart. This build's log held "the door list is empty"
			-- with a healthy-looking 128-group, 1250-door header.
			if gi == 1 and not group_sample_logged then
				group_sample_logged = true
				if g == nil then
					log(string.format("doors: group 0 did not read (groups 0x%X) - every group read will fail", groups_addr))
				else
					local cb = {}
					for s2 = 0, 7 do cb[#cb + 1] = string.format("%02X", buffer.readu8(g, s2)) end
					log(string.format("doors: group 0 ctrl %s slot0 id 0x%X rec 0x%X",
						table.concat(cb, " "), u64(g, 16), u64(g, 24)))
				end
			end
			if g ~= nil then
				-- The old read extracted zero records from a healthy table: it
				-- treated the first 16 bytes as a separate ctrl block and read
				-- id/rec from +16, which is actually the SECOND slot. The real
				-- layout is one 16-byte slot per door starting at the group's own
				-- offset 0 - the ctrl byte is the slot's first byte and doubles
				-- as the id's check value (group 0: ctrl 4D, id ...4D, and a
				-- valid heap pointer at +24 where the old code looked for slot 1).
				for s = 0, SLOTS_PER_GROUP - 1 do
					local base = s * 16
					local ctrl = buffer.readu8(g, base)
					if bit32.band(ctrl, 0x80) == 0 then
						local id = u64(g, base)
						local rec = u64(g, base + 8)
						if id ~= 0 and rec > 0x10000 and ctrl == bit32.band(id, 0x7F) then
							table.insert(list, { id = id, rec = rec })
						end
					end
				end
			end
		elseif phase == "doors" then
			if li >= #list then
				phase = "done"
				return
			end
			-- The first tick of this phase read list[li] while li was still at
			-- its 0 start: list[0] is nil in Lua, so every session died with
			-- "attempt to index nil with 'rec'" the moment the group walk
			-- finished, and the pcall turned that into doors-off for the whole
			-- game while the log said the table itself read fine.
			li += 1
			local e = list[li]
			if e == nil then
				phase = "done"
				return
			end
			local r = mem(e.rec, 0xF0)
			reads += 1
			if r ~= nil then
				local handle = buffer.readu32(r, 0x2C)
				local flags = buffer.readu32(r, 0x34)
				local open = half(buffer.readu16(r, 0xEA))
				local target = half(buffer.readu16(r, 0xEE))
				local x, y, z = nil, nil, nil
				if handle ~= 0x1FFFF then
					local idx = bit32.band(handle, 0x1FFFF)
					if idx < pool_cap then
						local slot = mem(pool_storage + idx * pool_stride, 0x80)
						reads += 1
						if slot ~= nil then
							local lx = buffer.readf32(slot, 0x70)
							local ly = buffer.readf32(slot, 0x74)
							local lz = buffer.readf32(slot, 0x78)
							local sector = buffer.readu32(slot, 0x7C)
							x = lx + SECTOR_M * i16(sector)
							y = ly + SECTOR_M * i16(bit32.rshift(sector, 16))
							z = lz
							if x ~= x or y ~= y or z ~= z or math.abs(x) > 20000.0 or math.abs(y) > 20000.0
								or math.abs(z) > 5000.0 then
								x, y, z = nil, nil, nil
							end
						end
					end
				end
				if x ~= nil then
					local d: Door = { id = e.id, rec = e.rec, x = x, y = y, z = z,
						flags = flags, open = open, target = target }
					d.opened = opened_ids[e.id]
					doors[e.id] = d
					table.insert(door_list, d)
				end
			end
		else
			return
		end
	end
end

-- Ask for the doors around a point (shared by every AI; the same cell is
-- re-queued only once every RESCAN_S, a request next to one already queued
-- or running is skipped, and the queue holds a few areas).
function D.request(x: number, y: number, z: number, r: number)
	local now = C.time.now
	local key = string.format("%d:%d:%d", math.floor(x / 10.0), math.floor(y / 10.0), math.floor(z / 4.0))
	local last = job_at[key]
	if last ~= nil and now - last < RESCAN_S then return end
	if active ~= nil and math.abs(active.x - x) <= NEAR_JOB_M and math.abs(active.y - y) <= NEAR_JOB_M then return end
	for _, q in queue do
		if math.abs(q.x - x) <= NEAR_JOB_M and math.abs(q.y - y) <= NEAR_JOB_M then return end
	end
	if #queue >= QUEUE_MAX then return end
	job_at[key] = now
	table.insert(queue, { x = x, y = y, z = z, r = r })
end

local function run_job(a: any)
	local now = C.time.now
	local checked, closed, opened_n = 0, 0, 0
	for _, d in door_list do
		local dx, dy, dz = d.x - a.x, d.y - a.y, d.z - a.z
		if dx * dx + dy * dy + dz * dz <= a.r * a.r then
			checked += 1
			local is_closed = d.open < 0.5 or d.target < 0.5
			local is_locked = bit32.band(d.flags, DOOR_LOCKED) ~= 0
			if (is_closed or is_locked) and not d.opened then
				closed += 1
				if calls + 2 > OPEN_CALLS_PER_TICK then break end
				calls += 2
				local broken = bit32.band(d.flags, DOOR_BROKEN_MASK) == DOOR_BROKEN_VALUE
				local hard = bit32.band(d.flags, DOOR_HARD_LOCKED) == DOOR_HARD_LOCKED
				call("OBJECT::_REQUEST_SET_DOOR_FLAGS", "u64,b,i32,i32,i32->", d.id, true, 1, 0, 0)
				call("OBJECT::_SET_DOOR_OPEN_RATIO", "u64,f32,b,i32->", d.id, 1.0, false, 2)
				d.opened = true
				d.forced_at = now
				table.insert(pending, d)
				opened_ids[d.id] = true
				opened_n += 1
				if broken or hard then
					if not force_logged then
						force_logged = true
						log(string.format("doors: forcing a door the table calls %s (flags 0x%X)",
							if broken then "broken" else "hard locked", d.flags))
					end
				else
					log(string.format("doors: unlocking and opening a closed door near (%.0f, %.0f)", a.x, a.y))
				end
			end
		end
	end
	if checked == 0 and not empty_logged then
		empty_logged = true
		local nd = math.huge
		local nx, ny = 0.0, 0.0
		for _, d in door_list do
			local dd = (d.x - a.x) * (d.x - a.x) + (d.y - a.y) * (d.y - a.y)
			if dd < nd then nd, nx, ny = dd, d.x, d.y end
		end
		if nd < math.huge then
			log(string.format("doors: no tracked door within %.0f m of (%.0f, %.0f) - the nearest is %.0f m away at (%.0f, %.0f); this area has no doors in the table",
				a.r, a.x, a.y, math.sqrt(nd), nx, ny))
		else
			log("doors: the door list is empty - the table walk found no records")
		end
	end
	log(string.format("doors: checked %d door(s) within %.0f m near (%.0f, %.0f): %d closed, %d opened",
		checked, a.r, a.x, a.y, closed, opened_n))
end

-- Read the open ratio back out of the record ~1.2 s later: "asked" is not
-- "opened", and a door the game refused stays shut.
local function verify_pending(now: number)
	if #pending == 0 then return end
	for i = #pending, 1, -1 do
		local d = pending[i]
		if now - (d.forced_at or now) < 1.2 then continue end
		local h = mem(d.rec + 0xEA, 2)
		if h == nil then
			open_gone += 1
			if open_gone <= 3 then
				log(string.format("doors: forced door is gone from the table (flags 0x%X)", d.flags))
			end
			d.attempts = (d.attempts or 0) + 1
			if d.attempts < 3 then
				d.opened = false
				opened_ids[d.id] = nil
				table.remove(pending, i)
			else
				table.remove(pending, i)
			end
			continue
		end
		local ratio = half(buffer.readu16(h, 0))
		table.remove(pending, i)
		if ratio >= 0.5 then
			d.open = ratio
			open_ok += 1
			if open_ok <= 3 then
				log(string.format("doors: forced door is open (ratio %.2f, flags 0x%X)", ratio, d.flags))
			end
		elseif ratio > 0.05 and (d.prev_ratio == nil or ratio > d.prev_ratio + 0.05) then
			-- Still swinging: one more 1.2 s instead of writing it off.
			d.prev_ratio = ratio
			d.forced_at = now
			table.insert(pending, d)
		else
			open_fail += 1
			d.attempts = (d.attempts or 0) + 1
			if open_fail <= 5 then
				log(string.format("doors: forced door did NOT open (ratio %.2f, target %.2f, flags 0x%X, try %d)",
					ratio, d.target, d.flags, d.attempts))
			end
			if d.attempts < 3 then
				d.opened = false
				opened_ids[d.id] = nil
			end
		end
	end
end

-- Door points near a spot, nearest first, capped. The search walks them as
-- explicit waypoints: the interior probe only ever held one point per
-- building, so a corridor with eight doors got one visit and the rest were
-- never looked at. Pure math over the list already read off the game's door
-- table - no natives, no extra reads.
function D.near(x: number, y: number, z: number, r: number, limit: number)
	if ok_mem ~= true or phase ~= "done" or #door_list == 0 then return {} end
	local out: { Door } = {}
	local r2 = r * r
	for _, d in door_list do
		local dx, dy, dz = d.x - x, d.y - y, d.z - z
		if dx * dx + dy * dy + dz * dz <= r2 then table.insert(out, d) end
	end
	table.sort(out, function(a: Door, b: Door): boolean
		local da = (a.x - x) * (a.x - x) + (a.y - y) * (a.y - y)
		local db = (b.x - x) * (b.x - x) + (b.y - y) * (b.y - y)
		return da < db
	end)
	while #out > limit do table.remove(out) end
	return out
end

local failed_logged = false

local function tick_once()
	local now = C.time.now
	calls = 0
	reads = 0
	if ok_mem == nil then
		ok_mem = mem_init(now)
		if ok_mem == true then phase = "groups" end
	end
	if ok_mem ~= true then return end
	if #job_at > 200 then
		for k, at in job_at do
			if now - at > 60.0 then job_at[k] = nil end
		end
	end
	verify_pending(now)
	mem_step(now)
	if #queue == 0 and active == nil then return end
	if active == nil then
		-- Most specific area first: a door spot before a wide sweep.
		local bi = 1
		for i = 2, #queue do
			if queue[i].r < queue[bi].r then bi = i end
		end
		local q = table.remove(queue, bi)
		active = { x = q.x, y = q.y, z = q.z, r = q.r, since = now }
	end
	-- A job runs on what has been read so far; the rest follows next ticks.
	if active ~= nil and (phase == "done" or now - active.since >= 2.0) then
		run_job(active)
		active = nil
	end
end

-- A crash in here used to stop the on_tick handler for the whole mod (VISE
-- stops the handler on an error), which is how a door bug took the phone app
-- down with it. Swallow it, say so once, and leave door forcing off.
function D.tick()
	local ok, err = pcall(tick_once)
	if not ok and not failed_logged then
		failed_logged = true
		ok_mem = false
		log("doors: the door module failed (" .. tostring(err) .. "); forcing doors is off this session")
	end
end

return D
