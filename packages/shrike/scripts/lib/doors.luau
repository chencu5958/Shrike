local D = {}
-- Shared doorway cache and opener for every unit, built on VISE 1.0.0's
-- guarded world door table instead of scanning objects:
--   VISE::_DOOR_SNAPSHOT / _DOOR_SNAPSHOT_AT  list the game's doors (u64 ids)
--   VISE::_DOOR_GET_POS                      world position of a streamed door
--   VISE::_DOOR_GET_INFO                     flags, open ratio, target ratio
-- Door positions are static, so the table is snapshotted once per session and
-- its ids are resolved in small slices per frame; every later request filters
-- the cached list. Doors that were not streamed in yet stay unresolved and are
-- retried when a new request arrives. Doors are unlocked/opened by id with
-- OBJECT::_REQUEST_SET_DOOR_FLAGS (mask 1, value 0) and
-- OBJECT::_SET_DOOR_OPEN_RATIO (ratio 1.0, mode 2).
local C = require("@/core")
local call = C.call
local log = C.log

local RESCAN_S = 30.0 -- same area request dedupe window
local NEAR_JOB_M = 12.0
local SCAN_PER_TICK = 12 -- door ids resolved per frame at most
local QUEUE_MAX = 8
local SNAPSHOT_RETRY_S = 5.0
local JOB_TIMEOUT_S = 30.0
local DOOR_LOCKED = 0x00000001
local DOOR_BROKEN_MASK = 0x00280000
local DOOR_BROKEN_VALUE = 0x00080000
local DOOR_HARD_LOCKED = 0x01000001

type Door = {
	id: any,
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

local snapshot_at = -99.0
local count = 0
local cursor = 0
local pass_done = false
local retry_pending = false
local ids: { [number]: any } = {}
local doors: { [any]: any } = {} -- id -> Door, or false when not streamed in yet
local door_list: { Door } = {}
local opened_ids: { [any]: boolean } = {}
local force_logged = false
-- Doors that were asked to open, read back a moment later: the two calls are
-- fire-and-forget, so "asked" is not "opened". Without the readback the crew
-- stood in front of a door the game had refused while the log said it opened.
local pending: { Door } = {}
local open_ok = 0
local open_fail = 0
local queue: { { x: number, y: number, z: number, r: number } } = {}
local job_at: { [string]: number } = {}
local active: any = nil
local logged_snapshot = false

local function take_snapshot(now: number)
	local ok, n = call("VISE::_DOOR_SNAPSHOT", "->i32")
	if not ok or type(n) ~= "number" or n < 0 then
		snapshot_at = now
		return false
	end
	count = n
	cursor = 0
	pass_done = false
	ids = {}
	doors = {}
	door_list = {}
	snapshot_at = now
	if not logged_snapshot then
		logged_snapshot = true
		log(string.format("doors: VISE door table has %d door(s)", count))
	end
	return true
end

-- Resolve up to SCAN_PER_TICK door ids: id -> position + flags. Doors whose
-- object is not streamed in stay marked false and are retried on the next pass.
local function scan_step(now: number)
	if count <= 0 then return end
	if pass_done then
		if not retry_pending then return end
		retry_pending = false
		cursor = 0
		pass_done = false
	end
	local budget = SCAN_PER_TICK
	while budget > 0 and cursor < count do
		local i = cursor
		cursor += 1
		budget -= 1
		local id = ids[i]
		if id == nil then
			local ok_id, got = call("VISE::_DOOR_SNAPSHOT_AT", "i32->u64", i)
			if ok_id and (type(got) == "string" or type(got) == "number") then
				id = got
				ids[i] = got
			end
		end
		if id ~= nil then
			local existing = doors[id]
			if existing == nil or existing == false then
				-- b + v3 is four return values, so read it without the 3-value
				-- call wrapper (which would drop z).
				local okp, b, x, y, z = pcall(vise.native.call, "VISE::_DOOR_GET_POS", "u64->b,v3", id)
				if okp and b == true and type(x) == "number" and type(y) == "number" and type(z) == "number" then
					local ok, ok_i, flags, open, target = pcall(vise.native.call, "VISE::_DOOR_GET_INFO", "u64->b,u32,f32,f32", id)
					if ok and ok_i == true then
						local d: Door = {
							id = id, x = x, y = y, z = z,
							flags = if type(flags) == "number" then flags else 0,
							open = if type(open) == "number" then open else 0.0,
							target = if type(target) == "number" then target else 0.0,
						}
						d.opened = opened_ids[id]
						doors[id] = d
						table.insert(door_list, d)
					end
				else
					doors[id] = false
				end
			end
		end
	end
	if cursor >= count then pass_done = true end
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
	-- New area: retry doors that were not streamed in on the last pass.
	if pass_done then retry_pending = true end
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
			if is_closed or is_locked then
				closed += 1
				local broken = bit32.band(d.flags, DOOR_BROKEN_MASK) == DOOR_BROKEN_VALUE
				local hard = bit32.band(d.flags, DOOR_HARD_LOCKED) == DOOR_HARD_LOCKED
				-- Try every closed door, including the ones the table calls broken
				-- or hard locked: the player can force several of those open by
				-- hand, and a crew that cannot get through a doorway cannot search
				-- the building at all. If the game refuses the call, nothing
				-- happens; the first attempt on each kind is logged, so a real run
				-- shows which flag bits actually refuse.
				if not d.opened then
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
					elseif opened_n == 1 or opened_n % 5 == 0 then
						log(string.format("doors: unlocking and opening a closed door near (%.0f, %.0f)", a.x, a.y))
					end
				end
			end
		end
	end
	log(string.format("doors: checked %d door(s) within %.0f m near (%.0f, %.0f): %d closed, %d opened",
		checked, a.r, a.x, a.y, closed, opened_n))
end

-- Read the forced doors back once the game had time to move them (~1.2 s). A
-- door that is still shut was refused: drop it from the opened set so a later
-- pass tries again, up to three times, and say so in the log.
local function verify_pending(now: number)
	if #pending == 0 then return end
	for i = #pending, 1, -1 do
		local d = pending[i]
		if now - (d.forced_at or now) < 1.2 then continue end
		table.remove(pending, i)
		local ok, ok_i, flags, open = pcall(vise.native.call, "VISE::_DOOR_GET_INFO", "u64->b,u32,f32,f32", d.id)
		local ratio = if ok and ok_i == true and type(open) == "number" then open else -1.0
		local fl = if type(flags) == "number" then flags else d.flags
		if ratio >= 0.5 then
			d.open = ratio
			open_ok += 1
			if open_ok <= 3 then
				log(string.format("doors: forced door is open (ratio %.2f, flags 0x%X)", ratio, fl))
			end
		else
			open_fail += 1
			d.attempts = (d.attempts or 0) + 1
			if open_fail <= 5 then
				log(string.format("doors: forced door did NOT open (ratio %s, target %.2f, flags 0x%X, try %d)",
					if ratio < 0.0 then "?" else string.format("%.2f", ratio), d.target, fl, d.attempts))
			end
			if d.attempts < 3 then
				d.opened = false
				opened_ids[d.id] = nil
			end
		end
	end
end

function D.tick()
	local now = C.time.now
	verify_pending(now)
	if #job_at > 200 then
		for k, at in job_at do
			if now - at > 60.0 then job_at[k] = nil end
		end
	end
	if #queue == 0 and active == nil and pass_done and not retry_pending then return end
	-- Snapshot the door table once per session when an area asks (retried every
	-- few seconds if the game is not ready yet).
	if count <= 0 then
		if #queue > 0 and now - snapshot_at >= SNAPSHOT_RETRY_S then take_snapshot(now) end
		if count <= 0 then return end
	end
	scan_step(now)
	if active == nil then
		if #queue == 0 then return end
		-- Start the most specific queued area first (a small door spot before a
		-- wide waypoint sweep).
		local bi = 1
		for i = 2, #queue do
			if queue[i].r < queue[bi].r then bi = i end
		end
		local q = table.remove(queue, bi)
		active = { x = q.x, y = q.y, z = q.z, r = q.r, since = now }
	end
	if active ~= nil then
		if pass_done then
			run_job(active)
			active = nil
		elseif now - active.since > JOB_TIMEOUT_S then
			log(string.format("doors: door table scan timed out near (%.0f, %.0f)", active.x, active.y))
			active = nil
		end
	end
end

return D
