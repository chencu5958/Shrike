local Ctx = {}
-- Shared helpers that more than one police module needs: interior detection (is
-- a point inside a building, the enterable buildings around a point) and the
-- crew's weapon handling. Kept in one place so police_scan / police_engage /
-- police_search / police_support can be separate files without requiring each
-- other (see DESIGN.md, section 9).
local C = require("@/core")
local call = C.call
local log = C.log
local dist = C.dist
local valid = C.valid
local position = C.position

-- The unit that runs its scene (heat, escalation, support calls, main logs) is
-- the one called for that scene; if every officer in it is down, the lead role
-- passes to the next police unit of the same scene. Each scene (an incident: a
-- call to the player or a fixed waypoint site) has its own lead.
local function is_lead(u: any): boolean
	return u.lead == true
end

-- Last-known spots of one scene: an officer down, a suspect last seen, or
-- someone shooting at officers. Every police unit of that scene reads its own
-- list, so spots never leak into another area's response.
type Lead = { x: number, y: number, z: number, at: number, kind: string, ped: string? }

local function leads_of(u: any): { Lead }
	local inc = u.incident
	if inc == nil then return {} end
	return inc.leads
end

local function push_lead(u: any, x: number, y: number, z: number, kind: string, who: string?)
	local inc = u.incident
	if inc == nil then return end
	local shared_leads = inc.leads
	local now = C.time.now
	for _, l in shared_leads do
		if dist(l.x, l.y, x, y) <= 8.0 and now - l.at <= 20.0 then
			l.x, l.y, l.z, l.at, l.kind, l.ped = x, y, z, now, kind, who
			return
		end
	end
	table.insert(shared_leads, { x = x, y = y, z = z, at = now, kind = kind, ped = who })
	if #shared_leads > 12 then table.remove(shared_leads, 1) end
end

-- Is a point or ped inside a building/interior? Used to send searches through
-- the doors and up the stairs instead of around the outside wall.
local function interior_id_at(x: number, y: number, z: number): number
	local ok, id = call("INTERIOR::GET_INTERIOR_AT_COORDS", "v3->i32", x, y, z)
	if ok and type(id) == "number" and id > 0 then return id end
	return 0
end

local function inside_point(x: number, y: number, z: number): boolean
	if interior_id_at(x, y, z) > 0 then return true end
	local ok, outside = call("INTERIOR::IS_COLLISION_MARKED_OUTSIDE", "v3->b", x, y, z)
	return ok and outside == false
end

local function inside_entity(e: string?): boolean
	if not valid(e) then return false end
	local x, y, z = position(e :: string)
	if x == nil or y == nil or z == nil then return false end
	return inside_point(x, y, z)
end

-- Enterable buildings around a point: scan a 4 m grid out to 24 m for interior
-- ids and keep the nearest probe of each interior (the entrance side).
-- Scanning runs a few probes per tick so it never stalls the frame; each cell
-- keeps its partial results, so officers can head to the first building found
-- while the rest of the grid is still being checked.
local INTERIOR_STEP = 4.0
local INTERIOR_RADIUS = 24.0
local interior_cache: { [string]: any } = {}
local interior_cache_n = 0

local function interior_points(ax: number, ay: number): { { number } }
	local pts = {}
	local n = math.floor(INTERIOR_RADIUS / INTERIOR_STEP)
	for gy = -n, n do
		for gx = -n, n do
			local ox, oy = gx * INTERIOR_STEP, gy * INTERIOR_STEP
			local d = math.sqrt(ox * ox + oy * oy)
			if d <= INTERIOR_RADIUS then table.insert(pts, { ax + ox, ay + oy, d }) end
		end
	end
	table.sort(pts, function(a: any, b: any): boolean return a[3] < b[3] end)
	return pts
end

local function nearby_interiors(ax: number, ay: number, az: number): { any }
	local key = string.format("%d:%d:%d", math.floor(ax / 8.0), math.floor(ay / 8.0), math.floor(az / 4.0))
	local now = C.time.now
	local hit = interior_cache[key]
	if hit == nil or now - hit.at > 20.0 then
		if hit == nil then
			if interior_cache_n >= 32 then
				table.clear(interior_cache)
				interior_cache_n = 0
			end
			interior_cache_n += 1
		end
		hit = { at = now, spots = {}, by_id = {}, pts = interior_points(ax, ay), next_i = 1, next_at = 0.0, done = false, az = az }
		interior_cache[key] = hit
	end
	if not hit.done and now >= hit.next_at then
		hit.next_at = now + 0.4
		local last = math.min(hit.next_i + 7, #hit.pts)
		for i = hit.next_i, last do
			local pt = hit.pts[i]
			local ok, id = call("INTERIOR::GET_INTERIOR_AT_COORDS", "v3->i32", pt[1], pt[2], hit.az + 1.0)
			if ok and type(id) == "number" and id > 0 then
				local okr, ready = call("INTERIOR::IS_INTERIOR_READY", "i32->b", id)
				if okr and ready == true then
					local prev = hit.by_id[id]
					if prev == nil or pt[3] < prev.d then
						hit.by_id[id] = { x = pt[1], y = pt[2], z = hit.az + 0.5, id = id, d = pt[3] }
					end
				end
			end
		end
		hit.next_i = last + 1
		if hit.next_i > #hit.pts then hit.done = true end
		local spots = {}
		for _, sp in hit.by_id do table.insert(spots, sp) end
		table.sort(spots, function(a: any, b: any): boolean return a.d < b.d end)
		hit.spots = spots
	end
	return hit.spots
end

-- One record per officer instead of seven parallel tables keyed by handle
-- (searcher / spot / tasked / task_target / shot_at / walk_at / assault_stall):
-- the Officer view of DESIGN.md, section 9 step 3. Reading a record creates it,
-- so the call sites stay one line each.
local function off_of(sc: any, h: string): any
	local t = sc.off
	if t == nil then
		t = {}
		sc.off = t
	end
	local r = t[h]
	if r == nil then
		r = {}
		t[h] = r
	end
	return r
end

local UNARMED_WEAPON = 0xA2719263 -- the game's unarmed / no-weapon hash

-- The crew's loadout: the same lists core measures weapon heat from, so there
-- is one copy of the hashes.
local PISTOLS = C.PISTOLS
local RIFLES = C.RIFLES
local PATROL_HEAVY = C.PATROL_HEAVY
local SMGS = C.SMGS
local MARKSMAN = C.MARKSMAN
local LMGS = C.LMGS
-- A chaotic call pile-up is the point of the mod, so this is sized for it:
-- one scene holds at most 12 ground units (director.CONFIG.max_ground) of up to
-- four officers, and several scenes can run side by side within active_m, so
-- 128 records filled up on armed officers alone. 512 leaves room for that plus
-- the corpses still waiting to be culled (each entry is a handle and a number).
local WEAPON_CAP = 512 -- peds whose given weapon is remembered at once
local WEAPON_STALE_S = 300.0 -- a record this old whose ped is gone is dropped
local PRUNE_CHECK = 64 -- handles one prune may look at: a full pass would be a hitch
local DEAD_AFTER_S = 10.0 -- a record this old is checked for a dead ped (a corpse never draws again)
local arm_at: { [string]: number } = {}
local given_weapon: { [string]: number } = {}
local arm_n = 0 -- entries in arm_at
local weapon_n = 0 -- entries in given_weapon
local arm_logged = false

local function drop_weapon(h: string)
	if arm_at[h] ~= nil then
		arm_at[h] = nil
		arm_n -= 1
	end
	if given_weapon[h] ~= nil then
		given_weapon[h] = nil
		weapon_n -= 1
	end
end

-- Make room for a new record one handle at a time. This used to be a
-- table.clear() of both tables at 128 entries, which threw away the record of
-- every officer still standing: the next draw_weapon handed each of them a
-- second weapon (the give is what draw_weapon trusts when GET_BEST_PED_WEAPON
-- answers 0) and the "gun / NO GUN" diagnostic went back to NO GUN. Peds that
-- no longer exist go first, then records the entity call cannot vouch for and
-- that are old, then the oldest - an unarmed record before an armed one - and
-- never the handle being written.
local prune_cursor = 0
local function prune_weapons(keep: string)
	local now = C.time.now
	local dropped = 0
	-- The liveness sweep walks a rotating slice of the table: a full pass over
	-- 512 records would be 512 native calls in one tick (a hitch on its own), so
	-- each prune looks at a slice and the next prune starts where this one
	-- stopped - a record the slice has not reached yet is simply checked later.
	local keys: { string } = {}
	for h in arm_at do table.insert(keys, h) end
	local n = #keys
	if n > 0 then
		local checked = 0
		for i = 1, n do
			if checked >= PRUNE_CHECK then break end
			local h = keys[((prune_cursor + i - 1) % n) + 1]
			local at = arm_at[h]
			if h ~= keep and at ~= nil then
				checked += 1
				-- A verified answer decides: 0 means the ped is gone, anything else
				-- means he is still there and keeps his record however long the
				-- fight lasts. Only a call that failed falls back to the timer,
				-- so an officer still standing at minute six is never re-armed.
				local ok, kind = call("ENTITY::GET_ENTITY_TYPE", "h->i32", h)
				local answered = ok == true and type(kind) == "number"
				local dead = false
				if answered and kind ~= 0 and now - at >= DEAD_AFTER_S then
					-- A body will never draw a weapon again, and the game keeps it
					-- around for a while, so the record is worthless the moment the
					-- ped dies (the second call is only made for records older than
					-- DEAD_AFTER_S, so a fresh give costs one call, not two).
					local ok2, is_dead = call("ENTITY::IS_ENTITY_DEAD", "h->b", h)
					dead = ok2 == true and is_dead == true
				end
				if (answered and kind == 0) or dead or (not answered and now - at >= WEAPON_STALE_S) then
					drop_weapon(h)
					dropped += 1
				elseif answered then
					arm_at[h] = now -- still standing: the record is current, not stale
				end
			end
		end
		prune_cursor = (prune_cursor + PRUNE_CHECK) % n
	end
	-- Still full: drop what is least likely to be a live officer first - a record
	-- old enough that the ped is probably a corpse by now, then an unarmed one,
	-- then the oldest - so a crew still in the fight keeps its record.
	while weapon_n >= WEAPON_CAP or arm_n >= WEAPON_CAP do
		local pick, pick_at, pick_free, pick_stale = nil, math.huge, false, false
		for h, at in arm_at do
			if h ~= keep then
				local free = given_weapon[h] == nil
				local stale = now - at >= WEAPON_STALE_S
				if pick == nil
					or (stale and not pick_stale)
					or (stale == pick_stale and free and not pick_free)
					or (stale == pick_stale and free == pick_free and at < pick_at) then
					pick, pick_at, pick_free, pick_stale = h, at, free, stale
				end
			end
		end
		if pick == nil then break end
		drop_weapon(pick)
		dropped += 1
	end
	if dropped > 0 then
		log(string.format("police unit: %d weapon record(s) dropped (cap %d, %d armed, %d tracked)",
			dropped, WEAPON_CAP, weapon_n, arm_n))
	end
end

-- Give a weapon and remember its hash. A scripted ped spawns with whatever its
-- outfit carries, and these outfits carry nothing (the assault debug printed
-- NO GUN for every officer), so they stood in the open with their fists out.
-- VISE::_GIVE_ITEM_TO_PED runs the game's own give task; the item lands a few
-- frames later.
local function give_gun(o: string, heavy: boolean, role: string?): number?
	if C.time.now - (arm_at[o] or -99.0) < 10.0 then return given_weapon[o] end
	if arm_at[o] == nil then arm_n += 1 end
	arm_at[o] = C.time.now
	if given_weapon[o] == nil and (weapon_n >= WEAPON_CAP or arm_n >= WEAPON_CAP) then prune_weapons(o) end
	-- A patrol's loadout has some spread: mostly a sidearm, but every so
	-- often an SMG or a shotgun instead - a whole crew of identical pistols
	-- read as staged, and in reality a patrol car carries more than one
	-- long gun. The roll is per give, and the walk starts at a random slot.
	-- Realistic tiers: a SWAT entry man mostly carries a rifle with an SMG
	-- for close work and one marksman rifle on the team; NOOSE (military
	-- kit) adds belt-fed MGs. Patrol keeps last round's spread.
	local pool: { number }
	if not heavy then
		pool = if math.random(100) <= 25 then PATROL_HEAVY else PISTOLS
	elseif role == "noose" then
		local r = math.random(100)
		pool = if r <= 20 then LMGS elseif r <= 35 then MARKSMAN else RIFLES
	else
		local r = math.random(100)
		pool = if r <= 15 then MARKSMAN elseif r <= 40 then SMGS else RIFLES
	end
	local start = math.random(#pool)
	for i = 0, #pool - 1 do
		local w = pool[((start - 1 + i) % #pool) + 1]
		local ok, res = call("VISE::_GIVE_ITEM_TO_PED", "h,u32,i32->i32", o, w, 1)
		if ok and res == 1 then
			if given_weapon[o] == nil then weapon_n += 1 end
			given_weapon[o] = w
			if not arm_logged then
				arm_logged = true
				log(string.format("police unit: the crew carried no weapon, giving one (0x%X)", w))
			end
			return w
		end
	end
	return nil
end

-- Take out the best weapon the ped carries (waypoint crews go in hot), and give
-- one first if the outfit came empty. A weapon handed over by the give task can
-- leave GET_BEST_PED_WEAPON at 0 even though the ped owns it and would draw it
-- in combat (VISE cookbook), so the hash we gave is selected directly instead
-- of trusting that answer - that is why the crew kept reading NO GUN and never
-- fired even after the give.
local function draw_weapon(o: string, heavy: boolean?, role: string?): boolean
	-- What this crew was given wins over "best": the game ranks a pistol above
	-- the patrol shotgun, so a man carrying both always drew the pistol. Only a
	-- ped with no record (a heavy handed a whole tactical collection) asks the
	-- game.
	local have = given_weapon[o]
	if have ~= nil then
		-- The record says one thing, the ped may say another: a weapon knocked
		-- loose in a brawl leaves the record behind, and draw_weapon then kept
		-- "selecting" a gun he did not own and returned true - the officer
		-- fought the rest of the call unarmed (a whole assault of
		-- "gun (not in hand)" in this log). Verify ownership, and on a miss
		-- drop the record and fall through to best-weapon and a fresh give.
		local okh, has = call("WEAPON::HAS_PED_GOT_WEAPON", "h,u32,b->b", o, have, false)
		if okh and has == true then
			arm_at[o] = C.time.now
			call("WEAPON::SET_CURRENT_PED_WEAPON", "h,u32,b,i32,b,b,i32->", o, have, true, 0, false, false, 0)
			return true
		end
		drop_weapon(o)
	end
	local ok, w = call("WEAPON::GET_BEST_PED_WEAPON", "h,b->u32", o, false)
	if ok and type(w) == "number" and w ~= 0 and w ~= UNARMED_WEAPON then
		call("WEAPON::SET_CURRENT_PED_WEAPON", "h,u32,b,i32,b,b,i32->", o, w, true, 0, false, false, 0)
		return true
	end
	-- Nothing recorded and nothing to ask the game about: hand one over, then
	-- select what the give task accepted (the item lands a few frames later, so
	-- the next draw re-selects it).
	local give = give_gun(o, heavy == true, role)
	if give ~= nil then
		call("WEAPON::SET_CURRENT_PED_WEAPON", "h,u32,b,i32,b,b,i32->", o, give, true, 0, false, false, 0)
		return true
	end
	return false
end

-- Record a weapon the caller handed over itself (the patrol trunk shotgun is
-- given in main.luau, not here). Without the record draw_weapon asks the game
-- for the "best" weapon, and that ranks a pistol over the shotgun: every patrol
-- officer that had both drew the pistol while the shotgun item sat in the
-- inventory, which is exactly what the log showed ("gun" for every crew slot).
local function mark_given(o: string, w: number)
	if arm_at[o] == nil then arm_n += 1 end
	arm_at[o] = C.time.now
	if given_weapon[o] == nil then
		if weapon_n >= WEAPON_CAP or arm_n >= WEAPON_CAP then prune_weapons(o) end
		weapon_n += 1
	end
	given_weapon[o] = w
end

Ctx.off_of = off_of
Ctx.interior_id_at = interior_id_at
Ctx.inside_point = inside_point
Ctx.is_lead = is_lead
Ctx.leads_of = leads_of
Ctx.push_lead = push_lead
Ctx.inside_entity = inside_entity
Ctx.nearby_interiors = nearby_interiors
Ctx.give_gun = give_gun
Ctx.mark_given = mark_given
Ctx.draw_weapon = draw_weapon
Ctx.given_weapon = given_weapon
Ctx.UNARMED_WEAPON = UNARMED_WEAPON
return Ctx
