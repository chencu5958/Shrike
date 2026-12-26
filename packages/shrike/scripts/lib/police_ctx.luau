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
local arm_at: { [string]: number } = {}
local given_weapon: { [string]: number } = {}
local arm_n = 0
local arm_logged = false

-- Give a weapon and remember its hash. A scripted ped spawns with whatever its
-- outfit carries, and these outfits carry nothing (the assault debug printed
-- NO GUN for every officer), so they stood in the open with their fists out.
-- VISE::_GIVE_ITEM_TO_PED runs the game's own give task; the item lands a few
-- frames later.
local function give_gun(o: string, heavy: boolean): number?
	if C.time.now - (arm_at[o] or -99.0) < 10.0 then return given_weapon[o] end
	arm_at[o] = C.time.now
	if given_weapon[o] == nil and arm_n >= 128 then
		table.clear(arm_at)
		table.clear(given_weapon)
		arm_n = 0
	end
	for _, w in (if heavy then RIFLES else PISTOLS) do
		local ok, res = call("VISE::_GIVE_ITEM_TO_PED", "h,u32,i32->i32", o, w, 1)
		if ok and res == 1 then
			given_weapon[o] = w
			arm_n += 1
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
local function draw_weapon(o: string, heavy: boolean?): boolean
	local ok, w = call("WEAPON::GET_BEST_PED_WEAPON", "h,b->u32", o, false)
	if ok and type(w) == "number" and w ~= 0 and w ~= UNARMED_WEAPON then
		call("WEAPON::SET_CURRENT_PED_WEAPON", "h,u32,b,i32,b,b,i32->", o, w, true, 0, false, false, 0)
		return true
	end
	local have = given_weapon[o]
	if have == nil then have = give_gun(o, heavy == true) end
	if have ~= nil then
		call("WEAPON::SET_CURRENT_PED_WEAPON", "h,u32,b,i32,b,b,i32->", o, have, true, 0, false, false, 0)
		return true
	end
	return false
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
Ctx.draw_weapon = draw_weapon
Ctx.given_weapon = given_weapon
Ctx.UNARMED_WEAPON = UNARMED_WEAPON
return Ctx
