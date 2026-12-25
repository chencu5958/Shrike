local D = {}
-- Shared doorway map and incremental door checks for every unit.
--
-- A crew walking into a building or a yard is stopped by a closed (or locked)
-- door. Opening it needs the game's own door system. Bulk door-hash scans over
-- hundreds of hashes fault the game, so doors are found the slow way instead:
-- a unit asks for an area, a queue pool walks the object list near that area a
-- couple of objects per tick and looks each one up once. Results live in one
-- shared map keyed by the object handle, so every AI (and every later call at
-- the same place) reuses them. Natives (GTA VI 1.0.2.1 door report):
-- OBJECT::_IS_PROP_A_DOOR, OBJECT::_GET_DOOR_FROM_ENTITY, OBJECT::IS_DOOR_CLOSED,
-- OBJECT::_REQUEST_SET_DOOR_FLAGS (unlock: mask 1, value 0),
-- OBJECT::_SET_DOOR_OPEN_RATIO (open: ratio 1.0, mode 2).
local C = require("@/core")
local call = C.call
local log = C.log
local valid = C.valid

-- Entity list types to look through for objects (the list type that returns
-- items through MISC::_GET_OBJECT_FROM_INDEXED_ITEM is found on first use).
local OBJECT_KINDS = { 3, 4 }
local CHECK_PER_TICK = 8 -- objects looked at per script tick at most
local QUEUE_MAX = 8
local RESCAN_S = 30.0
local CACHE_MAX = 512
local NEAR_JOB_M = 12.0 -- a request this close to one already queued/running is the same job

type DoorState = { id: string?, closed: boolean?, opened: boolean?, at: number }
local map: { [string]: DoorState } = {}
local map_n = 0
local queue: { { x: number, y: number, z: number, r: number } } = {}
local job_at: { [string]: number } = {}
local active: any = nil -- current area scan: { x, y, z, items, i, seen, doors, closed, opened_n }
local kind_logged = false
local area_log_at = -99.0

local function itemset_objects(kind: number, x: number, y: number, z: number, r: number): { string }
	local out: { string } = {}
	local ok_set, set = call("ITEMSETS::CREATE_ITEMSET", "b->i32", true)
	if not ok_set then return out end
	if call("ENTITY::_GET_ENTITIES_NEAR_POINT", "v3,f32,i32,i32->i32", x, y, z, r, set, kind) then
		local ok_n, n = call("ITEMSETS::GET_ITEMSET_SIZE", "i32->i32", set)
		if ok_n and type(n) == "number" then
			local last = math.min(n, 160) - 1
			for i = 0, last do
				local ok_i, item = call("ITEMSETS::GET_INDEXED_ITEM_IN_ITEMSET", "i32,i32->i32", i, set)
				if ok_i then
					local ok_e, e = call("MISC::_GET_OBJECT_FROM_INDEXED_ITEM", "i32->h", item)
					if ok_e and valid(e) then table.insert(out, e) end
				end
			end
		end
	end
	call("ITEMSETS::DESTROY_ITEMSET", "i32->", set)
	return out
end

-- Ask for the doors around a point (shared by every AI; the same cell is
-- re-queued only once every RESCAN_S, a request next to one already queued
-- or running is skipped, and the queue holds a few areas).
function D.request(x: number, y: number, z: number, r: number)
	local key = string.format("%d:%d:%d", math.floor(x / 10.0), math.floor(y / 10.0), math.floor(z / 4.0))
	local last = job_at[key]
	if last ~= nil and C.time.now - last < RESCAN_S then return end
	if active ~= nil and math.abs(active.x - x) <= NEAR_JOB_M and math.abs(active.y - y) <= NEAR_JOB_M then return end
	for _, q in queue do
		if math.abs(q.x - x) <= NEAR_JOB_M and math.abs(q.y - y) <= NEAR_JOB_M then return end
	end
	if #queue >= QUEUE_MAX then return end
	job_at[key] = C.time.now
	table.insert(queue, { x = x, y = y, z = z, r = r })
end

function D.tick()
	local now = C.time.now
	if #job_at > 200 then
		for k, at in job_at do
			if now - at > 60.0 then job_at[k] = nil end
		end
	end
	if active == nil then
		if #queue == 0 then return end
		-- Start the most specific queued area first (a small door spot before a
		-- wide waypoint sweep): one entity query, then the per-object door
		-- checks are spread over the next ticks.
		local bi = 1
		for i = 2, #queue do
			if queue[i].r < queue[bi].r then bi = i end
		end
		local q = table.remove(queue, bi)
		local items: { string }? = nil
		local kind_used = 0
		for _, k in OBJECT_KINDS do
			local list = itemset_objects(k, q.x, q.y, q.z, q.r)
			if not kind_logged then
				log(string.format("doors: area scan kind %d -> %d object(s) within %.0f m", k, #list, q.r))
			end
			if #list > 0 then items = list; kind_used = k; break end
		end
		kind_logged = true
		if items == nil then return end
		if now - area_log_at >= 5.0 then
			area_log_at = now
			log(string.format("doors: scanning %d object(s) near (%.0f, %.0f) within %.0f m (kind %d)",
				#items, q.x, q.y, q.r, kind_used))
		end
		active = { x = q.x, y = q.y, z = q.z, r = q.r, items = items, i = 1, seen = 0, doors = 0, closed = 0, opened_n = 0 }
		return
	end
	local a = active
	-- A small area (the car blocked at a gate) finishes quickly; wide sweeps
	-- stay gentle on the frame.
	local budget = if a.r ~= nil and a.r <= 25.0 then 24 else CHECK_PER_TICK
	while budget > 0 and a.i <= #a.items do
		local h = a.items[a.i]
		a.i += 1
		budget -= 1
		if valid(h) then
			a.seen += 1
			pcall(function()
				local ok_d, is_door = call("OBJECT::_IS_PROP_A_DOOR", "h->b", h)
				if not (ok_d and is_door == true) then return end
				a.doors += 1
				local ok_id, id = call("OBJECT::_GET_DOOR_FROM_ENTITY", "h->u64", h)
				if not (ok_id and (type(id) == "string" or type(id) == "number")) then return end
				local ok_c, closed = call("OBJECT::IS_DOOR_CLOSED", "u64->b", id)
				local st = map[h]
				if st == nil then
					if map_n >= CACHE_MAX then
						table.clear(map)
						map_n = 0
					end
					map_n += 1
					st = { at = now }
					map[h] = st
				end
				st.id, st.at = id :: string, now
				st.closed = ok_c and closed == true
				if st.closed then
					a.closed += 1
					-- Doors that cannot be unlocked (fully locked) merely refuse.
					if not st.opened then
						call("OBJECT::_REQUEST_SET_DOOR_FLAGS", "u64,b,i32,i32,i32->", id, true, 1, 0, 0)
						call("OBJECT::_SET_DOOR_OPEN_RATIO", "u64,f32,b,i32->", id, 1.0, false, 2)
						st.opened = true
						a.opened_n += 1
						if a.opened_n == 1 or a.opened_n % 5 == 0 then
							log(string.format("doors: unlocking and opening a closed door near (%.0f, %.0f)", a.x, a.y))
						end
					end
				end
			end)
		end
	end
	if a.i > #a.items then
		if a.doors > 0 then
			log(string.format("doors: checked %d object(s) near (%.0f, %.0f): %d door(s), %d closed, %d opened",
				a.seen, a.x, a.y, a.doors, a.closed, a.opened_n))
		end
		active = nil
	end
end

D.map = map

return D
