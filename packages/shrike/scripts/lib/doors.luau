local D = {}
-- Doors the crews walk through. VISE 1.0.0 exposes the game's world door table
-- with guarded reads:
--   VISE::_DOOR_FIND_NEAREST (x,y,z,r) -> closest streamed door id (0 if none)
--   VISE::_DOOR_GET_INFO     (id)      -> flags, open ratio, target ratio
--   OBJECT::_REQUEST_SET_DOOR_FLAGS / OBJECT::_SET_DOOR_OPEN_RATIO to open one
--
-- Every _DOOR_* call is a guarded walk of the 1250-door table (2-8 ms), and the
-- old code snapshotted all 1250 doors and resolved them slice by slice: about
-- three seconds of native time spread over a minute of 13-40 ms ticks (the
-- "perf: doors" lines), while all it ever answered was "which doors are near
-- this point". _DOOR_FIND_NEAREST answers exactly that in one call, so the
-- snapshot and the background scan are gone: a request now costs one lookup and
-- the two calls that open the door, once, and nothing runs in between.
local C = require("@/core")
local call = C.call
local log = C.log

local RESCAN_S = 30.0 -- same area request dedupe window
local NEAR_JOB_M = 12.0
local QUEUE_MAX = 8
local VERIFY_S = 1.2 -- let the game move the door before reading it back
-- One door native a tick: two calls a frame is up to 16 ms, four (the job loop
-- plus the readback in one tick) is the 38.8 ms "perf: doors" in the log.
local CALLS_PER_TICK = 1

local queue: { { x: number, y: number, z: number, r: number } } = {}
local job_at: { [string]: number } = {}
local active: any = nil
local opened: { [any]: number } = {}
local pending: { any } = {}
local no_door: { [string]: boolean } = {}
local calls = 0

local function take(): boolean
	if calls >= CALLS_PER_TICK then return false end
	calls += 1
	return true
end

local function find_nearest(x: number, y: number, z: number, r: number): any
	local ok, got = call("VISE::_DOOR_FIND_NEAREST", "f32,f32,f32,f32->u64", x, y, z, r)
	if not ok then return nil end
	if type(got) ~= "string" and type(got) ~= "number" then return nil end
	if got == 0 or got == "0" then return nil end
	return got
end

local function cell(x: number, y: number): string
	return string.format("%d:%d", math.floor(x / 10.0), math.floor(y / 10.0))
end

-- Ask for the door around a point (shared by every AI). The same cell is
-- re-queued only once every RESCAN_S, a request next to one already queued or
-- running is skipped, and the queue holds a few areas.
function D.request(x: number, y: number, z: number, r: number)
	local now = C.time.now
	local key = cell(x, y)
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

-- Read the forced door back once the game had time to move it (~1.2 s). A door
-- that is still shut was refused: forget it so a later request tries again.
local function verify(now: number)
	if #pending == 0 then return end
	local p = pending[1]
	if now - p.at < VERIFY_S then return end
	if not take() then return end
	table.remove(pending, 1)
	local ok, ok_i, flags, open = call("VISE::_DOOR_GET_INFO", "u64->b,u32,f32,f32", p.id)
	local ratio = if ok and ok_i == true and type(open) == "number" then open else -1.0
	if ratio >= 0.5 then
		log(string.format("doors: forced door is open (ratio %.2f)", ratio))
	elseif ratio > 0.05 and (p.tries or 0) < 3 then
		-- Still swinging: read it again next second instead of writing it off.
		p.tries = (p.tries or 0) + 1
		p.at = now
		table.insert(pending, 1, p)
	else
		log(string.format("doors: forced door did NOT open (ratio %s, flags 0x%X)",
			if ratio < 0.0 then "?" else string.format("%.2f", ratio),
			if type(flags) == "number" then flags else 0))
		opened[p.id] = nil
	end
end

function D.tick()
	local now = C.time.now
	calls = 0
	verify(now)
	if #job_at > 200 then
		for k, at in job_at do
			if now - at > 60.0 then job_at[k] = nil end
		end
	end
	if #no_door > 200 then
		for k in no_door do no_door[k] = nil end
	end
	if active == nil and #queue > 0 then
		-- Most specific area first: a door spot before a wide sweep.
		local bi = 1
		for i = 2, #queue do
			if queue[i].r < queue[bi].r then bi = i end
		end
		local q = table.remove(queue, bi)
		active = { x = q.x, y = q.y, z = q.z, r = q.r }
	end
	if active == nil then return end
	if active.id == nil then
		if not take() then return end
		active.id = find_nearest(active.x, active.y, active.z, active.r)
		if active.id == nil then
			local key = cell(active.x, active.y)
			if not no_door[key] then
				no_door[key] = true
				log(string.format("doors: no streamed door within %.0f m near (%.0f, %.0f)",
					active.r, active.x, active.y))
			end
			-- Only streamed doors are found, so a doorway the game has not
			-- streamed in yet reads as "no door": retry that cell in 5 s instead
			-- of holding the request off for the full RESCAN_S window.
			job_at[key] = now - (RESCAN_S - 5.0)
			active = nil
		end
		return
	end
	-- Opened in the last two minutes: a door the player shut again after that
	-- is worth one more request, and the log says so.
	if opened[active.id] ~= nil and now - opened[active.id] < 120.0 then
		active = nil
		return
	end
	if not take() then return end
	if active.unlocked == nil then
		-- Unlock (mask 1, value 0), then swing it open on the next tick.
		active.unlocked = true
		call("OBJECT::_REQUEST_SET_DOOR_FLAGS", "u64,b,i32,i32,i32->", active.id, true, 1, 0, 0)
		return
	end
	call("OBJECT::_SET_DOOR_OPEN_RATIO", "u64,f32,b,i32->", active.id, 1.0, false, 2)
	opened[active.id] = now
	table.insert(pending, { id = active.id, at = now, x = active.x, y = active.y })
	log(string.format("doors: unlocking and opening the door near (%.0f, %.0f)", active.x, active.y))
	active = nil
end

return D
