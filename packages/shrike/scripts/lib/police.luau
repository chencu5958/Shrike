local P = {}
-- Shrike police: threat handling, active searching, passing police, backup/heat escalation, tank and air support.
local C = require("@/core")
local Doors = require("@/doors")
local M = require("@/dispatch")
local Dir = require("@/director")
type Unit = any
local log = C.log
local VERSION = C.VERSION
local OPT = C.OPT
local warned = C.warned
local call = C.call
local valid = C.valid
local play = C.play
local me = C.me
local position = C.position
local dist = C.dist
local near = C.near
local find_ped_type = C.find_ped_type
local finite = C.finite
local road = C.road
local pair_of = C.pair_of
local alive = C.alive
local crew_of_any = C.crew_of_any
local people_near = C.people_near
local health = C.health
local fires_at = C.fires_at
local weapon_heat = C.weapon_heat
local weapon_heat_of = C.weapon_heat_of
local wanted_state = C.wanted_state
local units = C.units
local COUNT = C.COUNT
local time = C.time
local ped_type = C.ped_type
-- The unit that runs its scene (heat, escalation, support calls, main logs)
-- is the one called for that scene; if every officer in it is down, lead_tick
-- hands that role to the next police unit of the same scene. Each scene (an
-- incident: a call to the player or a fixed waypoint site) has its own lead.
local function is_lead(u: Unit): boolean
	return u.lead == true
end
local VEHICLES = C.VEHICLES
local FIND_M = C.FIND_M
local SPAWN_M = C.SPAWN_M
local MIN_SPAWN_M = C.MIN_SPAWN_M
local SPAWN_RINGS = C.SPAWN_RINGS
local SNAP_M = C.SNAP_M
local ARRIVE_M = C.ARRIVE_M
local STAY_S = C.STAY_S
local AWAY_M = C.AWAY_M
local KEEP_S = C.KEEP_S
local DRIVE_FLAGS = C.DRIVE_FLAGS
local DRIVE_V = C.DRIVE_V
local STOP_V = C.STOP_V
local STUCK_S = C.STUCK_S
local STUCK_M = C.STUCK_M
local TOW_V = C.TOW_V
local WANDER_FLAGS = C.WANDER_FLAGS
local AGAIN_S = C.AGAIN_S
local THREAT_M = C.THREAT_M
local THREAT_FAR_M = C.THREAT_FAR_M
local THREAT_COOL_S = C.THREAT_COOL_S
local SEARCH_S = C.SEARCH_S
local SEARCH_M = C.SEARCH_M
local SEARCH_TASK_S = C.SEARCH_TASK_S
local BACKUP_EVERY_S = C.BACKUP_EVERY_S
local BACKUPS_MAX = C.BACKUPS_MAX
local HEAT_BACKUP = C.HEAT_BACKUP
local HEAT_SWAT = C.HEAT_SWAT
local HEAT_NOOSE = C.HEAT_NOOSE
local HEAT_ALL = C.HEAT_ALL
local HEAT_COOL = C.HEAT_COOL
local ENGAGE_AGAIN_S = C.ENGAGE_AGAIN_S
local RETARGET_S = C.RETARGET_S
local STALL_S = C.STALL_S
local DRAW_M = C.DRAW_M
local DRAW_AGAIN_S = C.DRAW_AGAIN_S
local JOIN_M = C.JOIN_M
local JOIN_AGAIN_S = C.JOIN_AGAIN_S
local OFFICER_FIGHT = C.OFFICER_FIGHT
local ALWAYS_FLEE = C.ALWAYS_FLEE
local NEVER_FLEE = C.NEVER_FLEE
local USE_COVER = C.USE_COVER
local FIRE_M = C.FIRE_M
local HURT_SHARE = C.HURT_SHARE
local CARE_S = C.CARE_S
local REACH_M = C.REACH_M
local NOTHING_S = C.NOTHING_S
local QUIET_AFTER_S = C.QUIET_AFTER_S
local MAX_SCENE_S = C.MAX_SCENE_S
local EMPTY_HANDLE = C.EMPTY_HANDLE
local GUN = C.GUN

-- Ready to fight, once: and they react to being attacked on their own.
local function police_ready(sc: any, o: string)
	if sc.ready[o] then return end
	sc.ready[o] = true
	for _, a in OFFICER_FIGHT do
		call("PED::SET_PED_COMBAT_ATTRIBUTES", "h,i32,b->", o, a, true)
	end
	call("PED::SET_PED_COMBAT_ATTRIBUTES", "h,i32,b->", o, ALWAYS_FLEE, false)
	call("PED::SET_PED_FLEE_ATTRIBUTES", "h,i32,b->", o, NEVER_FLEE, true)
	call("PED::SET_PED_COMBAT_ATTRIBUTES", "h,i32,b->", o, USE_COVER, true)
	-- The bodyguard set from the trainer (configure_guard): these config flags
	-- and combat range are what make a ped actually fire on a target handed to
	-- TASK_COMBAT_PED instead of only drawing the gun and shouting warnings.
	for _, f in { { 222, true }, { 724, true }, { 183, false }, { 33, false }, { 223, false }, { 41, false } } do
		call("PED::SET_PED_CONFIG_FLAG", "h,i32,b->", o, f[1], f[2])
	end
	call("PED::SET_PED_COMBAT_ATTRIBUTES", "h,i32,b->", o, 8, false)
	call("PED::SET_PED_COMBAT_ABILITY", "h,i32->", o, 2)
	call("PED::SET_PED_ACCURACY", "h,i32->", o, 85)
	-- Offensive movement + far combat range so the native combat AI closes in
	-- and fires instead of standing around aiming without shooting.
	call("PED::SET_PED_COMBAT_MOVEMENT", "h,i32->", o, 2)
	call("PED::SET_PED_COMBAT_RANGE", "h,i32->", o, 3)
	call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", o, false)
end

-- Last-known spots of one scene: an officer down, a suspect last seen, or
-- someone shooting at officers. Every police unit of that scene reads its own
-- list, so spots never leak into another area's response.
type Lead = { x: number, y: number, z: number, at: number, kind: string, ped: string? }
local function leads_of(u: Unit): { Lead }
	local inc = u.incident
	if inc == nil then return {} end
	return inc.leads
end
local function push_lead(u: Unit, x: number, y: number, z: number, kind: string, who: string?)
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

-- Walk straight at a point instead of along the game's navmesh route: used by
-- waypoint assault so a wide gate or yard opening the map pathing does not
-- connect is still walked through. Short straight hops keep the aim on the
-- opening; if the ped makes no gain for 1.2 s it is glided straight at the
-- point for a burst (the navmesh is refusing the gap, not the wall).
local function walk_direct(sc: any, o: string, tx: number, ty: number, tz: number, speed: number)
	local ox, oy, oz = position(o)
	if ox == nil or oy == nil then return end
	local now = C.time.now
	local d = dist(ox, oy, tx, ty)
	sc.walk = sc.walk or {}
	local w = sc.walk[o]
	if d <= 1.6 then
		sc.walk[o] = nil
		return
	end
	if w == nil or dist(w.tx, w.ty, tx, ty) > 2.0 or now - w.at > 4.0 then
		w = { tx = tx, ty = ty, at = now, best = d, stall_at = now, hop_at = -9.0 }
		sc.walk[o] = w
	end
	local ux, uy = (tx - ox) / d, (ty - oy) / d
	if d < w.best - 0.35 then
		w.best, w.stall_at = d, now
	end
	if now - w.stall_at >= 1.2 then
		call("TASK::CLEAR_PED_TASKS", "h,b->", o, false)
		call("ENTITY::SET_ENTITY_VELOCITY", "h,v3->", o, ux * speed, uy * speed, 0.0)
		w.stall_at = now - 0.45
		w.hop_at = now + 0.3
		return
	end
	if now - w.hop_at >= 0.45 then
		w.hop_at = now
		local hop = math.min(d, 5.0)
		call("TASK::TASK_GO_TO_COORD_ANY_MEANS", "h,v3,f32,h,b,u32,f32->", o,
			ox + ux * hop, oy + uy * hop, oz or tz, speed, EMPTY_HANDLE, false, 0, -1.0)
	end
end

-- With no one to fight: officers fan out in different directions around the
-- anchors (you, where threats were last seen, shared leads) instead of all
-- picking the same corner. If the spot is inside a building they go through
-- the door to the exact 3D point and search room by room at that floor level.
local function search_poll(u: Unit, px: number, py: number, pz: number, only: { [string]: boolean }?)
	local sc = u.scene
	local now = C.time.now
	for k, _v in sc.spot do
		if not alive(k) then sc.spot[k] = nil end
	end
	local living: { string } = {}
	for _, o in u.crew do
		if alive(o) then table.insert(living, o :: string) end
	end
	-- Number all searching officers so their directions are spread over the
	-- whole circle, across units of the same scene too.
	local total, base = 0, 0
	for _, v in C.units_in(u.incident, "police") do
		if v.phase == "out" and v.scene ~= nil and v.role ~= "tank" and v.role ~= "air" then
			for _, o in v.crew do
				if alive(o) then
					total += 1
					if v ~= u then base += 1 end
				end
			end
		end
	end
	local spin = (now * 0.35) % (math.pi * 2)
	for i, o in living do
		if only ~= nil and not only[o] then continue end
		local ox, oy, oz = position(o)
		if ox ~= nil and oy ~= nil then
			local s = sc.spot[o]
			-- A door that could not be reached in its whole task window is
			-- remembered so the next pick goes to another building instead.
			if s ~= nil and s.door ~= nil and now - s.at >= SEARCH_TASK_S then
				if dist(ox, oy, s.x, s.y) > 6.0 and (s.fx == nil or dist(ox, oy, s.fx, s.fy) <= 3.0) then
					sc.bad_doors = sc.bad_doors or {}
					sc.bad_doors[s.door] = now
					if is_lead(u) and not sc.bad_logged then
						sc.bad_logged = true
						log("police unit: a building could not be entered, trying another")
					end
				end
			end
			local arrived = s ~= nil and dist(ox, oy, s.x, s.y) <= 2.0
			-- Wait a few seconds after reaching a spot before moving on, so
			-- the game gets a real look around instead of re-tasking every tick.
			local dwell_ok = s == nil or now - s.at >= 3.5
			if s == nil or now - s.at >= SEARCH_TASK_S or (arrived and dwell_ok) then
				-- Candidate anchors: where threats were lost, shared leads, else you.
				local cands: { any } = {}
				for _, a in sc.anchors do
					table.insert(cands, { x = a[1], y = a[2], z = a[3] })
				end
				for _, l in leads_of(u) do
					if now - l.at <= 120.0 and dist(l.x, l.y, px, py) <= 140.0 then
						table.insert(cands, { x = l.x, y = l.y, z = l.z, ped = l.ped })
					end
				end
				local ax, ay, az, lead_ped = px, py, pz, nil
				if #cands > 0 then
					table.sort(cands, function(a: any, b: any): boolean
						return dist(ox, oy, a.x, a.y) < dist(ox, oy, b.x, b.y)
					end)
					local pick = cands[((base + i - 1) % #cands) + 1]
					ax, ay, az, lead_ped = pick.x, pick.y, pick.z, pick.ped
				end
				local gidx = base + i
				local n = math.max(total, 1)
				local inside = inside_point(ax, ay, az)
				-- Already in a building while the anchor is outside: keep
				-- searching this building around where the officer is now,
				-- instead of turning round and walking back to the street.
				if inside_entity(o) and not inside then
					ax, ay, az = ox, oy, oz or az
					inside = true
				end
				-- A lead with an entity (suspect, body) still around: walk to the
				-- entity so the game's navigation takes doors and stairs.
				if lead_ped ~= nil and valid(lead_ped) then
					local tx, ty, tz = position(lead_ped)
					sc.spot[o] = { x = tx or ax, y = ty or ay, at = now }
					call("TASK::TASK_GO_TO_ENTITY", "h,h,i32,f32,f32->", o, lead_ped, 15000, 2.0, 2.0)
				elseif inside then
					if not sc.inside_logged then
						sc.inside_logged = true
						log("police unit: searching inside a building")
					end
					Doors.request(ax, ay, az, 30.0)
					-- First walk to the exact spot inside (same floor Z), then
					-- move between rooms around it instead of standing outside.
					-- The game's own navigation handles the doors, gates and
					-- stairs; pushing there by hand only bounced off the walls.
					local officer_inside = inside_entity(o)
					local bx, by, bz = ax, ay, az
					if officer_inside then bx, by, bz = ox, oy, oz or az end
					if dist(ox, oy, bx, by) > 4.0 then
						sc.spot[o] = { x = bx, y = by, at = now }
						call("TASK::TASK_GO_TO_COORD_ANY_MEANS", "h,v3,f32,h,b,u32,f32->", o, bx, by, bz, 1.8, EMPTY_HANDLE, false, 0, -1.0)
					else
						local tx, ty = bx, by
						for try = 0, 3 do
							local ang = (gidx - 1) * (math.pi * 2 / n) + spin + try * 1.2 + math.random() * 0.4
							local r = 1.2 + math.random() * 2.8
							local cx, cy = bx + math.cos(ang) * r, by + math.sin(ang) * r
							tx, ty = cx, cy
							if not officer_inside or inside_point(cx, cy, bz) then break end
						end
						sc.spot[o] = { x = tx, y = ty, at = now }
						call("TASK::TASK_GO_TO_COORD_ANY_MEANS", "h,v3,f32,h,b,u32,f32->", o, tx, ty, bz, 1.4, EMPTY_HANDLE, false, 0, -1.0)
					end
				else
					-- Outside: every other officer goes to check an enterable
					-- building nearby (interior probes), the rest fan out in
					-- different directions on the street.
					local door = nil
					local doors = nearby_interiors(ax, ay, az)
					if #doors > 0 and i % 2 == 1 then
						local start = (math.floor((gidx - 1) / 2) + math.floor(now / 10.0)) % #doors + 1
						for k = 0, #doors - 1 do
							local d = doors[(start - 1 + k) % #doors + 1]
							local bad = sc.bad_doors ~= nil and sc.bad_doors[d.id] ~= nil and now - sc.bad_doors[d.id] < 120.0
							local taken = false
							for other, os in sc.spot do
								if other ~= o and os ~= nil and dist(os.x, os.y, d.x, d.y) < 8.0 then taken = true; break end
							end
							if not bad and not taken then door = d; break end
						end
					end
					if door ~= nil then
						Doors.request(door.x, door.y, door.z, 12.0)
						if not sc.building_logged then
							sc.building_logged = true
							log("police unit: checking an enterable building nearby")
						end
						sc.spot[o] = { x = door.x, y = door.y, at = now, door = door.id, fx = ox, fy = oy }
						call("TASK::TASK_GO_TO_COORD_ANY_MEANS", "h,v3,f32,h,b,u32,f32->", o, door.x, door.y, door.z, 2.0, EMPTY_HANDLE, false, 0, -1.0)
					else
						local chosen_x, chosen_y = nil, nil
						for try = 0, 3 do
							local ang = (gidx - 1) * (math.pi * 2 / n) + spin + try * 1.1 + math.random() * 0.4
							local r = 6.0 + math.random() * (SEARCH_M - 6.0)
							local tx, ty = ax + math.cos(ang) * r, ay + math.sin(ang) * r
							local taken = false
							for other, os in sc.spot do
								if other ~= o and os ~= nil and dist(os.x, os.y, tx, ty) < 8.0 then taken = true; break end
							end
							chosen_x, chosen_y = tx, ty
							if not taken then break end
						end
						-- Put the spot on the walkable navmesh before tasking it: an
						-- angle/radius pick lands in walls, fences and canals often
						-- enough that the officer walks at it until the 1.2 s stall
						-- kick shoves him sideways. One query per spot (a spot is
						-- re-picked every 10 s) is cheaper than a stuck officer, and
						-- the game's own ped navmesh is the one the walk task uses.
						do
							local nx, ny = C.navmesh_point(chosen_x :: number, chosen_y :: number, az, 8.0)
							if nx ~= nil and ny ~= nil then
								chosen_x, chosen_y = nx, ny
							end
						end
						sc.spot[o] = { x = chosen_x :: number, y = chosen_y :: number, at = now }
						call("TASK::TASK_GO_TO_COORD_ANY_MEANS", "h,v3,f32,h,b,u32,f32->", o, chosen_x :: number, chosen_y :: number, az, 2.0, EMPTY_HANDLE, false, 0, -1.0)
					end
				end
			end
		end
	end
end

-- Fleeing suspects: when the shooting stops but a fresh suspect lead is far
-- away (they ran or drove off), the crew gets back into its car and drives
-- after the nearest one instead of walking. On arrival, or if they are lost,
-- the normal search / fight code takes over again. Returns true while driving.
local function pursuit_poll(u: Unit, px: number, py: number, pz: number): boolean
	local sc = u.scene
	local now = C.time.now
	-- The tank is too slow to chase anyone; the helicopter chases in air_poll.
	if u.role == "air" or u.role == "tank" then return false end
	local car = u.car
	if car == nil or not valid(car) then return false end
	local driver = u.crew[1]
	if driver == nil or not alive(driver) then return false end
	local dx, dy = position(driver)
	local cx, cy = position(car)
	if dx == nil or dy == nil or cx == nil or cy == nil then return false end
	local is_boat = u.role == "boat" or u.boat == true
	-- Nearest recent suspect lead far enough from the crew to be worth chasing.
	-- A live ped is only followed while the crew has line of sight to it;
	-- otherwise the stored last-seen spot is used (no wallhack tracking).
	local tx, ty, tz, best_d, seen_ped, seen_wanted = nil, nil, nil, math.huge, nil, false
	for _, l in leads_of(u) do
		if now - l.at <= 75.0 and string.find(l.kind, "suspect") ~= nil then
			local lx, ly, lz = l.x, l.y, l.z
			local seen = nil
			if l.ped ~= nil and valid(l.ped) and alive(l.ped) then
				local _, los = call("ENTITY::HAS_ENTITY_CLEAR_LOS_TO_ENTITY", "h,h,b,b->b", driver, l.ped, true, true)
				if los == true then
					local x, y, z = position(l.ped)
					if x ~= nil and y ~= nil then lx, ly, lz = x, y, z or lz; seen = l.ped end
				end
			end
			local d = dist(dx, dy, lx, ly)
			if d > 50.0 and d < best_d then
				tx, ty, tz, best_d, seen_ped = lx, ly, lz, d, seen
				-- A wanted suspect (hit-and-run driver, carjacker) is chased and
				-- arrested, not shot at from the boat.
				seen_wanted = string.find(l.kind, "wanted") ~= nil
			end
		end
	end
	if tx == nil then
		u.pursuit = nil
		return false
	end
	-- Coast Guard boat: only chases along the water (a suspect in the water or
	-- on another boat); the crew stays aboard and the gunner fires from it.
	if is_boat then
		if not M.in_water(tx, ty, tz) then
			u.pursuit = nil
			return false
		end
		u.pursuit = { tx = tx, ty = ty, tz = tz }
		if u.polls % 8 == 0 then M.boat_drive(u, tx, ty, tz) end
		if u.polls % 4 == 0 and seen_ped ~= nil and not seen_wanted and valid(u.crew[2]) then
			call("TASK::TASK_VEHICLE_SHOOT_AT_PED", "h,h,f32->", u.crew[2], seen_ped, 2.0)
		end
		if is_lead(u) and u.pursuit_logged ~= true then
			u.pursuit_logged = true
			log("coast guard: chasing a fleeing suspect on the water")
		end
		return true
	end
	local living: { string } = {}
	for _, o in u.crew do
		if alive(o) then table.insert(living, o :: string) end
	end
	if #living == 0 then return false end
	local _, seated = call("PED::IS_PED_SITTING_IN_VEHICLE", "h,h->b", driver, car)
	if seated == true then
		u.pursuit = { tx = tx, ty = ty, tz = tz }
		if best_d <= 28.0 then
			-- Caught up: get out and take them on foot.
			for _, o in living do
				call("TASK::TASK_LEAVE_VEHICLE", "h,h,i32,h,u64,i32->", o, car, 0, EMPTY_HANDLE, 0, 0)
			end
			u.pursuit = nil
			u.pursuit_hold = now + 30.0
			sc.search_from = now
			sc.anchors[1] = { tx, ty, tz }
			if is_lead(u) then log("police unit: caught up with the fleeing suspect, getting out") end
			return false
		end
		if u.polls % 4 == 0 then M.drive_to(u, tx, ty, tz) end
		return true
	end
	-- Not in the car: only chase if the car is parked close by.
	if dist(dx, dy, cx, cy) > 60.0 then
		u.pursuit = nil
		return false
	end
	if u.pursuit == nil then
		u.pursuit = { tx = tx, ty = ty, tz = tz }
		if is_lead(u) then log("police unit: getting back in the car to chase a fleeing suspect") end
	end
	if u.polls % 4 == 0 then
		for i, o in living do
			local seat = if i == 1 then -1 else i - 2
			call("TASK::TASK_ENTER_VEHICLE", "h,h,i32,i32,f32,i32->", o, car, -1, seat, 2.0, 1)
		end
	end
	return true
end

-- A named suspect from a bystander report (the other driver in a bad crash, a
-- carjacker): not armed, so the crew goes in to arrest instead of shooting.
-- The suspect is shared as a "wanted suspect" lead so the pursuit code can
-- follow them on foot, in a car, from the air or by boat (with line of sight,
-- never shooting); once an officer is on top of them the game's arrest task
-- takes over and the scene winds down shortly after the arrest.
local function wanted_poll(u: Unit, sc: any, inc: any, px: number, py: number, pz: number): boolean
	if inc == nil or inc.wanted_ped == nil then return false end
	local w = inc.wanted_ped
	local now = C.time.now
	local sp = w.ped
	local label = if w.reason ~= nil then w.reason else "wanted"
	if not valid(sp) or not alive(sp) then
		inc.wanted_ped = nil
		if is_lead(u) then log(string.format("police unit: the %s suspect is down", label)) end
		return false
	end
	local sx, sy, sz = position(sp)
	if sx == nil or sy == nil then return false end
	if now - w.at > 120.0 then
		inc.wanted_ped = nil
		if is_lead(u) then log(string.format("police unit: the %s suspect got away", label)) end
		return false
	end
	-- Keep the suspect in the scene's lead list so pursuit_poll / air_poll can
	-- chase them; the "wanted" kind tells them to follow, not shoot.
	if is_lead(u) and (w.lead_at == nil or now - w.lead_at >= 1.5) then
		w.lead_at = now
		push_lead(u, sx, sy, sz or pz, "wanted suspect", sp)
	end
	local _, sp_in_veh = call("PED::IS_PED_IN_ANY_VEHICLE", "h,b,b,b->b", sp, false, true, false)
	local living: { string } = {}
	for _, o in u.crew do
		if alive(o) then table.insert(living, o :: string) end
	end
	if #living == 0 then return false end
	local best, best_d = nil, math.huge
	for _, o in living do
		local ox, oy = position(o)
		if ox ~= nil and oy ~= nil then
			local d = dist(ox, oy, sx, sy)
			if d < best_d then best, best_d = o, d end
		end
	end
	if best == nil then return false end
	-- Arrest in progress: hold them while the arrest sequence plays, then count
	-- them as in custody once the officer has stayed on them for a few seconds.
	if w.arrest_at ~= nil then
		if now - w.arrest_at >= 5.0 and best_d <= 4.5 then
			inc.wanted_ped = nil
			sc.search_from = now - SEARCH_S + 8.0
			-- Drop the fresh chase lead so the director does not keep sending
			-- air/patrol after a suspect already in custody.
			for i = #inc.leads, 1, -1 do
				if string.find(inc.leads[i].kind, "wanted") ~= nil then table.remove(inc.leads, i) end
			end
			if is_lead(u) then log(string.format("police unit: the %s suspect was arrested", label)) end
			u.doing = "suspect arrested"
			return true
		elseif now - w.arrest_at >= 6.0 and best_d > 4.5 then
			w.arrest_at = nil -- the suspect slipped away from the arresting officer
		else
			u.doing = "arresting the suspect"
			return true
		end
	end
	if sp_in_veh == true then
		-- Suspect is in a car: pull them over. When their car has stopped and
		-- an officer is close, order the driver out; while it is moving, drive
		-- after it (the crew gets back into its own car first).
		local okv, spv = call("PED::GET_VEHICLE_PED_IS_USING", "h,b->h", sp, false)
		local sp_speed = 0.0
		if okv and valid(spv) then
			local _, v = call("ENTITY::GET_ENTITY_SPEED", "h->f32", spv)
			if type(v) == "number" then sp_speed = v end
		end
		if sp_speed < 1.5 then
			if best_d <= 14.0 then
				if u.polls % 6 == 0 and okv and valid(spv) then
					call("TASK::TASK_LEAVE_VEHICLE", "h,h,i32,h,u64,i32->", sp, spv, 0, EMPTY_HANDLE, 0, 0)
				end
				-- The crew may have got back into its own car for the chase:
				-- get them out so they can walk up and cuff the driver.
				if u.polls % 5 == 0 and u.car ~= nil and valid(u.car) then
					for _, o in living do
						local _, seated = call("PED::IS_PED_SITTING_IN_VEHICLE", "h,h->b", o, u.car)
						if seated == true then
							call("TASK::TASK_LEAVE_ANY_VEHICLE", "h,i32,i32->", o, 0, 0)
						end
					end
				end
				if best_d > 2.6 and u.polls % 5 == 0 then
					call("TASK::TASK_GO_TO_ENTITY", "h,h,i32,f32,f32->", best, sp, 15000, 2.0, 3.0)
				end
				u.doing = "moving in to arrest the suspect"
				return true
			end
		else
			local car = u.car
			local driver = u.crew[1]
			if car ~= nil and valid(car) and driver ~= nil and alive(driver) then
				local dx, dy = position(driver)
				local cx, cy = position(car)
				if dx ~= nil and dy ~= nil and cx ~= nil and cy ~= nil then
					local _, seated = call("PED::IS_PED_SITTING_IN_VEHICLE", "h,h->b", driver, car)
					if seated == true then
						if u.polls % 4 == 0 then M.drive_to(u, sx, sy, sz or pz) end
						u.doing = "chasing the suspect's car"
						return true
					elseif dist(dx, dy, cx, cy) <= 60.0 then
						if u.polls % 4 == 0 then
							for i, o in living do
								local seat = if i == 1 then -1 else i - 2
								call("TASK::TASK_ENTER_VEHICLE", "h,h,i32,i32,f32,i32->", o, car, -1, seat, 2.0, 1)
							end
						end
						u.doing = "getting back in the car"
						return true
					end
				end
			end
		end
	end
	-- On foot (or the stopped car is out of reach): close in and cuff them.
	if u.car ~= nil and valid(u.car) and u.polls % 5 == 0 then
		for _, o in living do
			local _, seated = call("PED::IS_PED_SITTING_IN_VEHICLE", "h,h->b", o, u.car)
			if seated == true then
				call("TASK::TASK_LEAVE_ANY_VEHICLE", "h,i32,i32->", o, 0, 0)
			end
		end
	end
	if best_d > 2.6 then
		if u.polls % 5 == 0 then
			call("TASK::TASK_GO_TO_ENTITY", "h,h,i32,f32,f32->", best, sp, 15000, 2.0, 3.0)
		end
		u.doing = "chasing the suspect on foot"
		return true
	end
	w.arrest_at = now
	call("AUDIO::STOP_PED_SPEAKING", "h,b->", best, true)
	call("TASK::TASK_ARREST_PED", "h,h->", best, sp)
	if is_lead(u) then log(string.format("police unit: arresting the %s suspect", label)) end
	u.doing = "arresting the suspect"
	return true
end

-- Peds fighting the player or any officer, or shooting, remembered for a few seconds.
local function hot_near(u: Unit, ped: string, px: number, py: number, pz: number, radius: number): { [string]: number }
	u.hot = u.hot or {}
	local now = C.time.now
	for p, at in u.hot do
		if now - at > 6.0 or not alive(p) then u.hot[p] = nil end
	end
	local officers: { string } = {}
	for _, v in C.units_in(u.incident, "police") do
		if v.phase == "out" then
			for _, o in v.crew do
				if alive(o) then officers[#officers + 1] = o :: string end
			end
		end
	end
	for _, p in people_near(px, py, pz, radius, ped) do
		if alive(p) then
			-- A person already known to be fighting is re-tested once every 4 s
			-- instead of on every poll: the per-officer combat loop below is the
			-- expensive half of this scan, and a fight outlives the 6 s an entry
			-- stays hot for. The gap still lets a finished fight cool down, so
			-- the scene's heat can drop again.
			local seen_at = u.hot[p]
			if seen_at == nil or now - seen_at >= 4.0 then
				local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
				if cop ~= true then
					local hot = false
					local _, on_you = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, ped)
					if on_you == true then hot = true end
					if not hot then
						local _, shooting = call("PED::IS_PED_SHOOTING", "h->b", p)
						if shooting == true then hot = true end
					end
					if not hot then
						for _, o in officers do
							local _, on_them = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, o)
							if on_them == true then hot = true; break end
						end
					end
					if hot then u.hot[p] = now end
				end
			end
		end
	end
	-- Threats tracked by the police units of the same scene (distraction targets
	-- included) count for the tank and the helicopter gunships too, within
	-- their scan radius.
	for _, v in C.units_in(u.incident, "police") do
		if v.scene ~= nil and not v.scene.ended then
			for p, at in v.scene.threats do
				local x, y = position(p)
				if alive(p) and now - at <= THREAT_COOL_S and x ~= nil and y ~= nil and dist(x, y, px, py) <= radius then
					u.hot[p] = now
				end
			end
		end
	end
	return u.hot
end

-- The tank: its driver stays in it and fires the cannon at whoever is
-- attacking you or shoot near you.
local function tank_poll(u: Unit, ped: string, px: number, py: number, pz: number): boolean
	local sc, car, driver = u.scene, u.car, u.crew[1]
	if not valid(car) or not alive(driver) then return false end
	-- hot_near sweeps every ped within 95 m (three itemsets): cache the pick
	-- for half a second instead of running the sweep on every poll.
	local now = C.time.now
	if u.hot_best_at == nil or now - u.hot_best_at >= 0.5 or (u.hot_best ~= nil and not alive(u.hot_best)) then
		u.hot_best_at = now
		local best, best_d = nil, math.huge
		for p in hot_near(u, ped, px, py, pz, 95.0) do
			local x, y = position(p)
			if x ~= nil and y ~= nil then
				local d = dist(x, y, px, py)
				if d < best_d then best, best_d = p, d end
			end
		end
		u.hot_best = best
	end
	local best = u.hot_best
	if best ~= nil and not alive(best) then best = nil end
	if best ~= nil then
		-- No line of sight, no shot: a tank kept firing through the wall of
		-- the building the target had just run into.
		local _, los = call("ENTITY::HAS_ENTITY_CLEAR_LOS_TO_ENTITY", "h,h,b,b->b", car :: string, best, true, true)
		if los ~= true then
			u.doing = "no shot: no line of sight"
			return true
		end
		if not sc.tank_fired then
			sc.tank_fired = true
			log("tank unit: firing on a threat")
		end
		sc.acted, sc.quiet_since = true, C.time.now
		u.doing = "firing the cannon"
		if u.polls % 2 == 0 then
			call("TASK::TASK_VEHICLE_SHOOT_AT_PED", "h,h,f32->", driver, best, 2.0)
		end
		call("VEHICLE::SET_VEHICLE_SHOOT_AT_TARGET", "h,h,h,b,b->", car :: string, driver, best, true, true)
		return true
	end
	u.doing = if sc.acted then "securing" else "looking around"
	return C.time.now - sc.quiet_since < QUIET_AFTER_S
end

-- Fly the helicopter to a point over you (mission 4: follow/hold there).
local function heli_task(u: Unit, px: number, py: number, pz: number, speed: number, target_ped: string?)
	local pilot, car = u.crew[1], u.car
	if valid(pilot) and valid(car) then
		-- Mission 4 follows a target entity: give it the player on a normal call;
		-- a distraction helicopter holds over the waypoint instead. A chase
		-- passes the fleeing suspect as target_ped.
		local target = target_ped or (if u.site ~= nil then EMPTY_HANDLE else (me() or EMPTY_HANDLE))
		call("TASK::TASK_HELI_MISSION", "h,h,h,h,v3,i32,f32,f32,f32,i32,f32,i32,v3,v3->",
			pilot, car, EMPTY_HANDLE, target, px, py, pz, 4, speed, 20.0, -1.0, 80.0, 40.0, 10,
			0.0, 0.0, 0.0, 0.0, 0.0, 0.0)
	end
end

-- Send the helicopter away before the unit is released. A released helicopter
-- keeps its task, and a follow task would keep it over the player forever, so
-- it gets a far point to fly to first; the game owns it from there and culls
-- it once it is out of range.
function P.air_leave(u: Unit)
	local pilot, car = u.crew[1], u.car
	if not (valid(pilot) and valid(car)) then return end
	local x, y, z = position(car :: string)
	if x == nil or y == nil then return end
	local a = math.random() * math.pi * 2
	call("TASK::TASK_HELI_MISSION", "h,h,h,h,v3,i32,f32,f32,f32,i32,f32,i32,v3,v3->",
		pilot, car, EMPTY_HANDLE, EMPTY_HANDLE, x + math.cos(a) * 700.0, y + math.sin(a) * 700.0,
		(z or 60.0) + 120.0, 4, 45.0, 60.0, 200.0, 0, 0.0, 0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0)
end

-- The helicopter: it hovers over you and its gunners fire at the attackers.
local function air_poll(u: Unit, ped: string, px: number, py: number, pz: number): boolean
	local sc, car = u.scene, u.car
	if not valid(car) or not alive(u.crew[1]) then return false end
	if u.polls % 8 == 0 then
		call("VEHICLE::SET_HELI_BLADES_FULL_SPEED", "h->", car :: string)
		-- A player under a bridge, in a tunnel or indoors stands lower than the
		-- structure over them: following that height down pushes the
		-- helicopter into the deck. Hold the last commanded height instead and
		-- stay at least 45 m up while they are inside.
		local want = pz + 28.0
		if inside_point(px, py, pz) then
			want = math.max(u.air_z or want, pz + 45.0)
		end
		u.air_z = want
		heli_task(u, px, py, want, 20.0)
	end
	-- Same 95 m sweep as the tank: cached for half a second per helicopter.
	local now = C.time.now
	if u.hot_best_at == nil or now - u.hot_best_at >= 0.5 or (u.hot_best ~= nil and not alive(u.hot_best)) then
		u.hot_best_at = now
		local best, best_d = nil, math.huge
		for p in hot_near(u, ped, px, py, pz, 95.0) do
			local x, y = position(p)
			if x ~= nil and y ~= nil then
				local d = dist(x, y, px, py)
				if d < best_d then best, best_d = p, d end
			end
		end
		u.hot_best = best
	end
	local best = u.hot_best
	if best ~= nil and not alive(best) then best = nil end
	if best ~= nil then
		-- No line of sight, no shot: the gunners kept firing at a target that
		-- had already run inside, straight through the roof.
		local _, los = call("ENTITY::HAS_ENTITY_CLEAR_LOS_TO_ENTITY", "h,h,b,b->b", car :: string, best, true, true)
		if los ~= true then
			u.doing = "no shot from the air: no line of sight"
			return true
		end
		sc.acted, sc.quiet_since = true, C.time.now
		u.doing = "firing from the air"
		if u.polls % 4 == 0 then
			for i = 2, #u.crew do
				local g = u.crew[i]
				if alive(g) then
					call("TASK::TASK_VEHICLE_SHOOT_AT_PED", "h,h,f32->", g, best, 2.0)
				end
			end
		end
		return true
	end
	-- Nobody to shoot: chase a fleeing suspect lead. The aircrew only keeps
	-- following the live ped while it has line of sight from the helicopter;
	-- otherwise it flies to the last seen spot and looks around there (no
	-- wallhack tracking).
	local now2 = C.time.now
	local hx2, hy2 = position(car :: string)
	local lead, lead_d = nil, math.huge
	if hx2 ~= nil and hy2 ~= nil then
		for _, l in leads_of(u) do
			if now2 - l.at <= 75.0 and string.find(l.kind, "suspect") ~= nil then
				local lx, ly, lz = l.x, l.y, l.z
				local seen = nil
				if l.ped ~= nil and valid(l.ped) and alive(l.ped) then
					local _, los = call("ENTITY::HAS_ENTITY_CLEAR_LOS_TO_ENTITY", "h,h,b,b->b", car :: string, l.ped, true, true)
					if los == true then
						local x, y, z = position(l.ped)
						if x ~= nil and y ~= nil then lx, ly, lz = x, y, z or lz; seen = l.ped end
					end
				end
				local d = dist(hx2, hy2, lx, ly)
				if d > 35.0 and d < lead_d then
					lead, lead_d = { x = lx, y = ly, z = lz, ped = seen, d = d, wanted = string.find(l.kind, "wanted") ~= nil }, d
				end
			end
		end
	end
	if lead ~= nil then
		sc.acted, sc.quiet_since = true, C.time.now
		u.pursuit = { tx = lead.x, ty = lead.y, tz = lead.z }
		u.doing = "chasing a fleeing suspect from the air"
		if u.polls % 8 == 0 then
			heli_task(u, lead.x, lead.y, lead.z + 25.0, 22.0, (if lead.ped ~= nil then lead.ped else EMPTY_HANDLE))
		end
		if lead.d <= 45.0 and lead.ped ~= nil and lead.wanted ~= true then
			for i = 2, #u.crew do
				local g = u.crew[i]
				if alive(g) then
					call("TASK::TASK_VEHICLE_SHOOT_AT_PED", "h,h,f32->", g, lead.ped, 2.0)
				end
			end
		end
		return true
	end
	u.pursuit = nil
	u.doing = if sc.acted then "searching from the air" else "overhead"
	return C.time.now - sc.quiet_since < SEARCH_S
end

-- One shared look around the scene's anchor and every officer of that scene:
-- a fight that starts near one unit is seen by all of them (and by the heat).
-- The lists live on the incident, so scenes in different areas never share
-- threats or armed suspects.
local function scan_shared_threats(u: Unit, ped: string, px: number, py: number, pz: number)
	local inc = u.incident
	if inc == nil then return end
	local shared_hot, shared_suspects = inc.hot, inc.suspects
	local now = C.time.now
	if now - inc.last_scan < 1.1 then return end
	inc.last_scan = now
	for p, at in shared_hot do
		if not alive(p) or now - at > THREAT_COOL_S then shared_hot[p] = nil end
	end
	for p, at in shared_suspects do
		if not alive(p) or now - at > 8.0 then shared_suspects[p] = nil end
	end
	for i = #inc.leads, 1, -1 do
		if now - inc.leads[i].at > 120.0 then table.remove(inc.leads, i) end
	end
	local cops: { string } = {}
	for _, v in C.units_in(inc, "police") do
		if v.phase == "out" then
			for _, o in v.crew do
				if alive(o) then cops[#cops + 1] = o :: string end
			end
		end
	end
	local centers = { { px, py, pz } }
	for _, o in cops do
		if #centers >= 6 then break end
		local ox, oy, oz = position(o)
		if ox ~= nil and oy ~= nil and oz ~= nil then
			local far = true
			for _, c in centers do
				if dist(ox, oy, c[1], c[2]) < 35.0 then far = false; break end
			end
			if far then table.insert(centers, { ox, oy, oz }) end
		end
	end
	for _, c in centers do
		for _, p in people_near(c[1], c[2], c[3], THREAT_M, ped) do
			if alive(p) then
				local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
				if cop ~= true then
					local hot = false
					local _, on_you = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, ped)
					if on_you == true then hot = true end
					if not hot then
						local _, shooting = call("PED::IS_PED_SHOOTING", "h->b", p)
						if shooting == true then hot = true end
					end
					if not hot then
						for _, o in cops do
							local _, on_them = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, o)
							if on_them == true then hot = true; break end
						end
					end
					if hot then shared_hot[p] = now end
				end
			end
		end
	end
	-- Waypoint assault alerts of this scene (kept fresh by the assault unit):
	-- the waypoint is a disturbance in progress, so anyone around it who is
	-- not police goes into this scene's hot list at once, for its units.
	local alerts = inc.alerts
	if alerts ~= nil then
		for i = #alerts, 1, -1 do
			if now - alerts[i].at > 30.0 then table.remove(alerts, i) end
		end
		local marked, seen_n = 0, 0
		local alert_seen: { [string]: boolean } = {}
		local alert_cand: { { p: string, d: number } } = {}
		local function alert_people(ax2: number, ay2: number, az2: number)
			for _, p in people_near(ax2, ay2, az2, 35.0, ped) do
				if alive(p) and alert_seen[p] == nil then
					local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
					if cop ~= true then
						alert_seen[p] = true
						local x, y = position(p)
						local d = if x ~= nil and y ~= nil then dist(x, y, ax2, ay2) else 99.0
						table.insert(alert_cand, { p = p, d = d })
					end
				end
			end
		end
		for _, a in alerts do
			alert_people(a.x, a.y, a.z)
			local agz = C.ground_z(a.x, a.y)
			if agz ~= nil and math.abs(agz - a.z) > 2.0 then alert_people(a.x, a.y, agz) end
		end
		seen_n = #alert_cand
		table.sort(alert_cand, function(a: any, b: any): boolean return a.d < b.d end)
		-- Only the closest few at the waypoint are marked at a time: a busy
		-- street can have 90 people in the circle, and putting all of them into
		-- every unit's threat list at once blows the Luau tick budget. The
		-- director raises that cap as the scene's pressure grows (a big armed
		-- group needs more than six targets marked at once).
		local mark_cap = Dir.mark_cap(inc.director)
		for i = 1, math.min(#alert_cand, mark_cap) do
			shared_hot[alert_cand[i].p] = now
			marked += 1
		end
		if marked > 0 and now - inc.alert_log_at >= 10.0 then
			inc.alert_log_at = now
			log(string.format("police unit: assault alert at the waypoint: %d closest of %d near it treated as hostile", marked, seen_n))
		end
	end
	-- Armed people around the caller: only long guns / armed groups / already
	-- fighting ped count as suspects; a lone holstered pistol is left alone.
	local ours: { [string]: boolean } = { [ped] = true }
	for _, v in units do
		for _, o in v.crew do
			if o ~= nil then ours[o :: string] = true end
		end
	end
	local armed_near: { { p: string, heat: number } } = {}
	for _, p in people_near(px, py, pz, 45.0, ped) do
		if alive(p) and p ~= ped and not ours[p] then
			local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
			if cop ~= true then
				local _, armed = call("WEAPON::IS_PED_ARMED", "h,i32->b", p, 7)
				if armed == true then
					local _, w = call("WEAPON::GET_SELECTED_PED_WEAPON", "h->u32", p)
					local heat = weapon_heat_of(w)
					table.insert(armed_near, { p = p, heat = heat })
				end
			end
		end
	end
	for _, a in armed_near do
		local danger = a.heat >= 0.7 or shared_hot[a.p] ~= nil
		if not danger then
			local x, y = position(a.p)
			if x ~= nil and y ~= nil then
				for _, b in armed_near do
					if b.p ~= a.p then
						local bx, by = position(b.p)
						if bx ~= nil and by ~= nil and dist(x, y, bx, by) <= 15.0 then danger = true; break end
					end
				end
			end
		end
		if danger then shared_suspects[a.p] = now end
	end
end

-- Waypoint distraction: the officers were told there are armed criminals at
-- the map waypoint, so they scan a wider 45 m circle around the site and treat
-- anyone who is armed (even a holstered pistol), in a gang/security group, or
-- already fighting/shooting as a hostile target immediately - no hands-up
-- warning. Adding them to sc.threats sends the normal combat loop at them with
-- TASK_COMBAT_PED, which pulls the whole scene into a firefight and feeds heat.
local DISTRACTION_M = 45.0
-- One radius for both ends of a waypoint threat: the sweep keeps a target up to
-- this far from the marker, and the per-poll clean-up keeps it for the same
-- distance. Two different radii made targets in between appear and disappear
-- every second ("a threat lost" then "engaging" again).
local DISTRACTION_FAR_M = DISTRACTION_M + 55.0
local faction_groups: { [number]: boolean }? = nil
local function faction_group(hash: number): boolean
	if faction_groups == nil then
		faction_groups = {}
		local joaat = (vise :: any).joaat
		if type(joaat) == "function" then
			local names = {
				"AMBIENT_GANG_BALLAS", "AMBIENT_GANG_FAMILY", "AMBIENT_GANG_MARABUNTE", "AMBIENT_GANG_SALVA",
				"AMBIENT_GANG_LOST", "AMBIENT_GANG_MEXICAN", "AMBIENT_GANG_WEICHENG", "AMBIENT_GANG_HILLBILLY",
				"SECURITY_GUARD", "SECUROBOB",
				"GANG_1", "GANG_2", "GANG_9", "GANG_10", "GANG_11", "GANG_12", "GANG_13", "GANG_14",
				"GANG_15", "GANG_16", "GANG_17", "GANG_18", "GANG_19", "GANG_20", "GANG_21", "GANG_22",
				"GANG_23", "GANG_24", "GANG_25", "GANG_26", "GANG_27", "GANG_28", "GANG_29", "GANG_30",
				"GANG_31", "GANG_32", "GANG_33", "GANG_34", "GANG_35", "GANG_36", "GANG_37", "GANG_38",
				"GANG_39", "GANG_40",
			}
			for _, n in names do
				local ok, h = pcall(joaat, n)
				if ok and type(h) == "number" then faction_groups[h] = true end
			end
		end
	end
	return faction_groups[hash] == true
end

local function distraction_scan(u: Unit, sc: any, ped: string, px: number, py: number, pz: number)
	local now = C.time.now
	local officers: { string } = {}
	for _, v in C.units_in(u.incident, "police") do
		if v.phase == "out" then
			for _, o in v.crew do
				if alive(o) then officers[#officers + 1] = o :: string end
			end
		end
	end
	-- Everyone in range of the waypoint or of any officer on it: officers that
	-- walked into a building see the people inside (at their own interior spot),
	-- and a gang a little off the marker is still caught by the crew next to it.
	-- Assault mode (option) sweeps a wider circle around the waypoint, at the
	-- terrain height too, and into the interior spots of the buildings there.
	local assault = OPT.assault ~= false
	local reach = if assault then DISTRACTION_M + 15.0 else DISTRACTION_M
	local near_set: { [string]: boolean } = {}
	local near_n = 0
	local function add_near(x: number, y: number, z: number, r: number)
		if near_n >= 24 then return end -- keep each scan to a few dozen non-police people
		-- people_near returns an array: a one-variable loop would give the
		-- indices (1..n), not the ped handles.
		for _, p in people_near(x, y, z, r, ped) do
			if near_n >= 24 then break end
			if near_set[p] == nil then
				-- Filter police here: the list order from the game is arbitrary
				-- (hash order), so capping before filtering filled the 24 slots
				-- with nothing but ambient cops at a police-heavy spot and the
				-- scan reported 0 people with a crowd standing around.
				local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
				if cop ~= true then
					near_set[p] = true
					near_n += 1
				end
			end
		end
	end
	add_near(px, py, pz, reach)
	local gz = C.ground_z(px, py)
	if gz ~= nil and math.abs(gz - pz) > 2.0 then add_near(px, py, gz, reach) end
	-- Officer circles only where the anchor circle does not already cover the
	-- ground: with twenty officers around a waypoint this used to mean twenty
	-- more people_near sweeps per scan, which blew the Luau tick budget once
	-- the director started sending large responses. Extra circles are spaced at
	-- least one officer reach apart and capped at five.
	local officer_reach = if assault then 35.0 else 25.0
	local centers: { { number } } = { { px, py, reach } }
	for _, o in officers do
		if #centers > 5 then break end
		local ox, oy, oz = position(o)
		if ox ~= nil and oy ~= nil then
			local covered = dist(ox, oy, px, py) <= math.max(0.0, reach - officer_reach)
			if not covered then
				for _, c in centers do
					if dist(ox, oy, c[1], c[2]) < officer_reach then covered = true; break end
				end
			end
			if not covered then
				table.insert(centers, { ox, oy, officer_reach })
				add_near(ox, oy, oz or pz, officer_reach)
			end
		end
	end
	if assault then
		for i, sp in nearby_interiors(px, py, pz) do
			if i > 3 then break end
			add_near(sp.x, sp.y, sp.z, 15.0)
		end
	end
	if sc.dt_dbg == nil then
		sc.dt_dbg = true
		local ainfo = "no alert"
		local alerts = if u.incident ~= nil then u.incident.alerts else nil
		if alerts ~= nil and #alerts > 0 then
			local a = alerts[1]
			ainfo = string.format("alert (%.1f, %.1f, %.1f)x%d", a.x, a.y, a.z, #alerts)
		end
		log(string.format("police unit: scan debug: anchor (%.1f, %.1f, %.1f) r=%.0f non-cop=%d circles=%d; %s",
			px, py, pz, reach, near_n, #centers, ainfo))
	end
	local seen, fresh, targets = 0, 0, 0
	local found: { { p: string, heat: number } } = {}
	local why_new: { string } = {}
	for p, _v in near_set do
		if alive(p) then
			local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
			if cop ~= true then
				seen += 1
				local is_new = sc.threats[p] == nil
				local hit = not is_new
				local how: string? = nil
				if is_new then
					if OPT.assault ~= false then
						-- Assault mode: attack the area itself. Anyone at the
						-- waypoint who is not police is a target, like bodyguards
						-- told to clear the place; no need to ask the game about
						-- each one (keeps a 90-person crowd within the tick budget).
						hit, how = true, "in the area"
					else
						local armed, grp, rel_you, rel_cop = nil, nil, nil, nil
						local _, a = call("WEAPON::IS_PED_ARMED", "h,i32->b", p, 7)
						armed = a
						local _, g = call("PED::GET_PED_RELATIONSHIP_GROUP_HASH", "h->u32", p)
						grp = g
						local _, ry = call("PED::GET_RELATIONSHIP_BETWEEN_PEDS", "h,h->u32", p, ped)
						rel_you = ry
						for _, o in officers do
							local _, r = call("PED::GET_RELATIONSHIP_BETWEEN_PEDS", "h,h->u32", p, o)
							if type(r) == "number" and (rel_cop == nil or r > rel_cop) then rel_cop = r end
						end
						if armed == true then how = "armed"
						elseif type(grp) == "number" and faction_group(grp) then how = "faction"
						-- Hostile toward the player or toward the police (4 = dislike,
						-- 5 = hate): gang members who happen to be unarmed are still
						-- targets, and our officers are in the COP group so any gang
						-- that hates the police shows up here whatever its group name.
						elseif type(rel_you) == "number" and rel_you >= 4 then how = "hostile to you"
						elseif type(rel_cop) == "number" and rel_cop >= 4 then how = "hostile to police"
						end
						if how == nil then
							local _, sel = call("WEAPON::GET_SELECTED_PED_WEAPON", "h->u32", p)
							if type(sel) == "number" and sel ~= 0 and sel ~= 0xA2719263 then how = "weapon in hand" end
						end
						if how == nil then
							local _, shooting = call("PED::IS_PED_SHOOTING", "h->b", p)
							local _, melee = call("PED::IS_PED_IN_MELEE_COMBAT", "h->b", p)
							if shooting == true then how = "shooting"
							elseif melee == true then how = "fighting"
							end
						end
						if how == nil then
							-- Weapon up and aiming = provoking, even before a shot.
							local _, aiming = call("PED::_IS_PED_AIMING", "h->b", p)
							if aiming == true then how = "aiming at you" end
						end
						if how == nil then
							for _, o in officers do
								local _, c = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, o)
								if c == true then how = "in combat with police"; break end
							end
						end
						if how ~= nil then hit = true end
						if not hit and is_lead(u) then
							-- What the game says about people at the waypoint who were
							-- not taken as targets (first few a dispatch), so a missed
							-- gang shows its group hash and relations in the log.
							sc.dt_seen = sc.dt_seen or {}
							sc.dt_n = sc.dt_n or 0
							if sc.dt_seen[p] == nil and sc.dt_n < 8 then
								sc.dt_seen[p] = true
								sc.dt_n += 1
								log(string.format("police unit: waypoint ped skipped: group 0x%X armed=%s relYou=%s relCop=%s",
									if type(grp) == "number" then grp else 0, tostring(armed), tostring(rel_you), tostring(rel_cop)))
							end
						end
					end
				end
				if hit then
					-- A person found through an interior spot can sit in interior
					-- space hundreds of metres away in world coordinates: the
					-- debug showed an officer walking at a target 170 m off that
					-- was "inside" a building. Nobody can drive or walk to that,
					-- so it never enters the list.
					local tx2, ty2 = position(p)
					if tx2 == nil or ty2 == nil or dist(tx2, ty2, px, py) <= DISTRACTION_FAR_M then
						targets += 1
						sc.threats[p] = now
						local _, w = call("WEAPON::GET_SELECTED_PED_WEAPON", "h->u32", p)
						local heat = weapon_heat_of(w)
						sc.threat_heat[p] = heat
						found[#found + 1] = { p = p, heat = heat }
						if is_new then
							fresh += 1
							if how ~= nil then table.insert(why_new, how) end
						end
					end
				end
			end
		end
	end
	if is_lead(u) then
		if fresh > 0 and now - (sc.dt_log_at or -99.0) >= 2.0 then
			sc.dt_log_at = now
			log(string.format("police unit: %d armed/gang target(s) at the waypoint (%s), no warning - engaging",
				fresh, if #why_new > 0 then table.concat(why_new, ", ") else "threat"))
		end
		-- A summary line every 10 s (and once at the start) so a waypoint with
		-- nobody to fight, or a missed gang, is clear from the log.
		if sc.dt_sum_at == nil or now - sc.dt_sum_at >= 10.0 then
			sc.dt_sum_at = now
			log(string.format("police unit: waypoint scan: %d person(s) in range, %d target(s)", seen, targets))
		end
	end
	-- Share the result with the other units of the scene so they do not each
	-- repeat the sweep.
	if u.incident ~= nil then
		u.incident.dscan = found
		u.incident.dscan_at = now
	end
end

-- Off-scene support from the fight: hurt or down officers get an ambulance;
-- officers, police cars, you or the ground nearby on fire get the fire
-- department. Each is called once, and again only after the earlier unit left.
local function auto_support(u: Unit, sc: any, px: number, py: number, pz: number)
	if not is_lead(u) then return end
	local now = C.time.now
	local down_ped, hurt_ped, down, hurt, burning = nil, nil, 0, 0, false
	local function on_fire(e: string?): boolean
		if not valid(e) then return false end
		local _, on = call("FIRE::IS_ENTITY_ON_FIRE", "h->b", e :: string)
		return on == true
	end
	if on_fire(me()) and u.site == nil then burning = true end
	for _, v in C.units_in(u.incident, "police") do
		if v.phase ~= "gone" then
			if on_fire(v.car) then burning = true end
			for _, o in v.crew do
				if o ~= nil then
					local ok = o :: string
					if not alive(ok) then
						down += 1
						down_ped = down_ped or ok
					else
						if on_fire(ok) then burning = true end
						local h, m = health(ok)
						if h ~= nil and m ~= nil and m > 0 and h / m < 0.8 then
							hurt += 1
							hurt_ped = hurt_ped or ok
						end
					end
				end
			end
		end
	end
	if not burning and fires_at(px, py, pz, 35.0) > 0 then burning = true end
	-- Support goes to this scene's own site (nil: the player), and only when
	-- this scene has no such unit out already - another area's crew does not
	-- count, and is not replaced either.
	local site = u.site
	if OPT.auto_fire and burning and (sc.fire_at == nil or now - sc.fire_at >= 60.0)
		and C.active_in(u.incident, "fire") == nil then
		if M.send_key("fire", site) then
			sc.fire_at = now
			log("police unit: something is on fire, calling the fire department")
		end
	end
	if OPT.auto_ems and (hurt > 0 or (down > 0 and sc.ems_at == nil))
		and (sc.ems_at == nil or now - sc.ems_at >= 60.0)
		and C.active_in(u.incident, "ems") == nil then
		if M.send_key("ems", site, { patient = down_ped or hurt_ped }) then
			sc.ems_at = now
			log("police unit: an officer is hurt or down, calling an ambulance")
		end
	end
end

-- Player self-defence stays outside the gang threat list and heat: after the
-- player hurts officers, officers within 25 m with line of sight return fire.
-- While the player is actually wanted for it (stars on), they keep at it and
-- pursue up to 70 m instead of stopping at 40 m, so a wanted player is chased.
local function self_target(sc: any, o: string, ped: string, px: number, py: number): boolean
	if sc.player_assault ~= true then return false end
	-- Dispatch call: only turn on the player while he outguns (or matches) the
	-- other people in the fight; if the other shooters carry more firepower the
	-- crew finishes them first, then deals with the player.
	if sc.player_ok ~= true then return false end
	local chasing = (sc.player_wanted or 0) > 0
	local fresh = C.time.now - (sc.player_attacked_at or -99) <= 4.0
	if not fresh and not chasing then return false end
	local ox, oy = position(o)
	if ox == nil or oy == nil then return false end
	local d = dist(ox, oy, px, py)
	sc.self_task = sc.self_task or {}
	local drop = if chasing then 75.0 else 40.0
	if d > drop then
		if sc.self_task[o] ~= nil then
			sc.self_task[o] = nil
			sc.tasked[o] = nil
			call("TASK::CLEAR_PED_TASKS", "h,b->", o, false)
		end
		return false
	end
	if d > (if chasing then 70.0 else 25.0) then return false end
	local ok, los = call("ENTITY::HAS_ENTITY_CLEAR_LOS_TO_ENTITY", "h,h,b,b->b", o, ped, true, true)
	return ok and los == true
end

-- TASK_COMBAT_PED arguments in this build (rage.tools layout): combatFlags 0,
-- threatFlags 16 (advance and shoot rather than take cover), duration -1
-- (until done, in ms — the trainer's working call), last arg 0.
local COMBAT_FLAGS, COMBAT_THREAT, COMBAT_DURATION = 0, 16, -1
-- TASK_COMBAT_PED's script task id in this build (the trainer pins it to 21).
local FIGHT_TASK = 21

local function task_self_def(sc: any, o: string, ped: string)
	sc.self_task = sc.self_task or {}
	if C.time.now - (sc.self_task[o] or -99) < 1.5 then return end
	if not sc.self_logged then
		sc.self_logged = true
		log("police unit: the player is flagged as attacking the officers, defending against the player")
	end
	sc.self_task[o] = C.time.now
	call("AUDIO::STOP_PED_SPEAKING", "h,b->", o, true)
	call("TASK::TASK_COMBAT_PED", "h,h,u32,i32,i32,i32->", o, ped, COMBAT_FLAGS, COMBAT_THREAT, COMBAT_DURATION, 0)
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

-- HATE propagation for waypoint assault (verified VI natives: relationship
-- groups are the only relationship that propagates - single-ped pairs are not
-- used in this build). A script-owned group is registered and set to HATE
-- (5) against the game's COP group both ways; a provoked target is moved into
-- that group, so every member of the group and every officer (Shrike's or the
-- game's own, all in COP) is mutually hostile from then on. The group is set
-- to IGNORE (3) toward the player's group so the fight stays cop-vs-target
-- and the player is never turned on by this mechanism.
local COP_GROUP = 0xA49E591C
local HOSTILE_GROUP = 0x5A1E0A11
local hostile_ready = false
local hostile_ok = false
local hostile_checked = false
local function mark_hostile(p: string, ped: string, officer: string?)
	if not hostile_ready then
		hostile_ready = true
		-- ADD_RELATIONSHIP_GROUP layout (1.0.2.1): +0x00 u32 groupHash32,
		-- +0x08 u32* outHash -> BOOL. The second slot is an out pointer, so it
		-- needs a buffer passed by address; calling it without one wrote the
		-- out hash to address 0 and faulted the native trampoline.
		-- (_IS_REGISTERED_RELATIONSHIP_GROUP read back false for our script
		-- group even after the add, so trust the add's own BOOL and verify the
		-- effect below through GET_RELATIONSHIP_BETWEEN_PEDS.)
		local ob = buffer.create(16)
		local oka = call("PED::ADD_RELATIONSHIP_GROUP", "u32,buf->b", HOSTILE_GROUP, ob)
		hostile_ok = oka == true
		if hostile_ok then
			call("PED::SET_RELATIONSHIP_BETWEEN_GROUPS", "i32,u32,u32->", 5, HOSTILE_GROUP, COP_GROUP)
			call("PED::SET_RELATIONSHIP_BETWEEN_GROUPS", "i32,u32,u32->", 5, COP_GROUP, HOSTILE_GROUP)
			local okp, pgrp = call("PED::GET_PED_RELATIONSHIP_GROUP_HASH", "h->u32", ped)
			if okp and type(pgrp) == "number" and pgrp ~= 0 and pgrp ~= HOSTILE_GROUP and pgrp ~= COP_GROUP then
				call("PED::SET_RELATIONSHIP_BETWEEN_GROUPS", "i32,u32,u32->", 3, HOSTILE_GROUP, pgrp)
				call("PED::SET_RELATIONSHIP_BETWEEN_GROUPS", "i32,u32,u32->", 3, pgrp, HOSTILE_GROUP)
			end
		end
		log(string.format("police unit: hostile relationship group ready (added=%s)", tostring(hostile_ok)))
	end
	if not hostile_ok then return end
	local okp, pgrp = call("PED::GET_PED_RELATIONSHIP_GROUP_HASH", "h->u32", p)
	if okp and type(pgrp) == "number" and pgrp ~= HOSTILE_GROUP and pgrp ~= COP_GROUP then
		call("PED::SET_PED_RELATIONSHIP_GROUP_HASH", "h,u32->", p, HOSTILE_GROUP)
		if not hostile_checked and officer ~= nil then
			hostile_checked = true
			local okg, g = call("PED::GET_PED_RELATIONSHIP_GROUP_HASH", "h->u32", p)
			local okr, rel = call("PED::GET_RELATIONSHIP_BETWEEN_PEDS", "h,h->i32", p, officer)
			log(string.format("police unit: hostile group check: target group 0x%X, target->officer relation %s",
				if okg and type(g) == "number" then g else 0,
				if okr and type(rel) == "number" then tostring(rel) else "?"))
		end
	end
end

local function police_poll(u: Unit, ped: string, px: number, py: number, pz: number): boolean
	local sc = u.scene
	-- Ready from the start, so they react to being shot at at once (the tank's
	-- driver stays as he is, in the tank).
	for _, o in u.crew do
		if alive(o) and u.role ~= "tank" then police_ready(sc, o :: string) end
	end
	-- The player is only an enemy while actually wanted AND actually attacking
	-- the officers: a wanted level alone (from other crimes) or old stars must
	-- not make the crew turn on the player. Each poll checks the kind of
	-- evidence: player in combat with an officer, or an officer's last damage
	-- dealt by the player. Once the player attacked them they keep on him while
	-- he is wanted; when the wanted level is gone they go back to the unit's job.
	if sc.player_assault == true then
		-- Fighting the player for real: the engine's own reactions are wanted.
		if sc.calm == true then
			sc.calm = nil
			for _, o in u.crew do
				if alive(o) then call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", o :: string, false) end
			end
		end
		local wl_now = wanted_state(ped)
		sc.player_wanted = wl_now
		local attacking = false
		for _, o in u.crew do
			if alive(o) then
				local os = o :: string
				local _, c = call("PED::IS_PED_IN_COMBAT", "h,h->b", ped, os)
				if c == true then attacking = true; break end
				local okd, hit = call("ENTITY::_IS_ENTITY_LAST_DAMAGED_BY_ENTITY", "h,h,b,b->b", os, ped, false, false)
				if okd and hit == true then attacking = true; break end
			end
		end
		if attacking then sc.player_attacked_at = C.time.now end
		-- Once the player attacked the officers, they stay on him while he is
		-- wanted (stars on): that is the chase. The stars clearing ends it.
		if wl_now == 0 then
			sc.player_assault = false
			sc.player_wanted = nil
			sc.player_ok = nil
			sc.self_task = {}
			sc.tasked = {}
			sc.task_target = {}
			sc.calm = true
			for _, o in u.crew do
				if alive(o) then
					local os = o :: string
					call("TASK::CLEAR_PED_TASKS", "h,b->", os, false)
					-- Blocking non-temporary events: the engine's cop AI stops
					-- re-issuing a fight against the player from damage memory
					-- after the stars are gone. Script tasks still run.
					call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", os, true)
					-- Reset the alert meter so a filled one cannot restart the fight.
					call("PED::SET_PED_ALERTNESS", "h,i32->", os, 0)
				end
			end
			if is_lead(u) then
				log("police unit: wanted cleared, back to the job")
			end
		end
	end
	-- Safety net: with no wanted level an officer must never be in combat
	-- with the player (the engine's wanted response can latch onto a wanted
	-- player on its own). Pull such officers off and back to the unit's job.
	if sc.player_assault ~= true then
		local wl_now2 = wanted_state(ped)
		if wl_now2 == 0 then
			local off_n = 0
			for _, o in u.crew do
				if alive(o) then
					local os = o :: string
					if sc.calm ~= true then
						call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", os, true)
					end
					call("PED::SET_PED_ALERTNESS", "h,i32->", os, 0)
					local _, c = call("PED::IS_PED_IN_COMBAT", "h,h->b", os, ped)
					if c == true then
						call("TASK::CLEAR_PED_TASKS", "h,b->", os, false)
						sc.tasked[os] = nil
						sc.task_target[os] = nil
						off_n += 1
					end
				end
			end
			sc.calm = true
			if off_n > 0 and is_lead(u) and C.time.now - (sc.pull_log_at or -99) >= 5.0 then
				sc.pull_log_at = C.time.now
				log("police unit: no wanted level - officers pulled off the player")
			end
		elseif sc.calm == true then
			sc.calm = nil
			for _, o in u.crew do
				if alive(o) then call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", o :: string, false) end
			end
		end
	end
	-- This scene's shared threat and suspect lists (per incident, so another
	-- area's fight never leaks into this one).
	local inc = u.incident
	local shared_hot: { [string]: number } = if inc ~= nil then inc.hot else {}
	local shared_suspects: { [string]: number } = if inc ~= nil then inc.suspects else {}
	-- Waypoint assault (option): the crew gets out with weapons drawn and
	-- sweeps the area hot, instead of only reacting to what the scan flagged.
	if u.distraction == true and OPT.assault ~= false and u.role ~= "air" and u.role ~= "tank" then
		-- Keep this waypoint's assault alert fresh in its scene's alert queue
		-- (a disturbance in progress at the waypoint; see scan_shared_threats).
		if inc ~= nil then
			local fresh_alert = false
			for _, a in inc.alerts do
				if dist(a.x, a.y, px, py) <= 20.0 then a.at = C.time.now; fresh_alert = true; break end
			end
			if not fresh_alert then
				table.insert(inc.alerts, { x = px, y = py, z = pz, at = C.time.now })
				if #inc.alerts > 4 then table.remove(inc.alerts, 1) end
			end
		end
		local first = sc.assault_at == nil
		if first then
			sc.assault_at = C.time.now
			if is_lead(u) then log("police unit: weapons out, assaulting the area") end
		end
		for _, o in u.crew do
			if alive(o) then
				local key = o :: string
				if first or u.polls % 8 == 0 then
					draw_weapon(key, u.role == "swat" or u.role == "noose")
				end
			end
		end
	end
	sc.last_pos = sc.last_pos or {}
	sc.was_alive = sc.was_alive or {}
	for _, o in u.crew do
		if o ~= nil then
			local key = o :: string
			if alive(key) then
				local ox, oy, oz = position(key)
				if ox ~= nil and oy ~= nil and oz ~= nil then sc.last_pos[key] = { ox, oy, oz } end
				sc.was_alive[key] = true
			elseif sc.was_alive[key] ~= false then
				sc.was_alive[key] = false
				local lp = sc.last_pos[key]
				if lp ~= nil then
					push_lead(u, lp[1], lp[2], lp[3], "officer down", key)
					log(string.format("%s unit: an officer is down, last spot shared (%.0f m from %s)", u.svc.key,
						dist(lp[1], lp[2], px, py), (if u.distraction then "the waypoint" else "you")))
				end
			end
		end
	end
	if u.role == "tank" then return tank_poll(u, ped, px, py, pz) end
	if u.role == "air" then return air_poll(u, ped, px, py, pz) end
	auto_support(u, sc, px, py, pz)
	scan_shared_threats(u, ped, px, py, pz)
	-- Self-defence range is measured from the real player even for a unit whose
	-- scene anchor is a distant waypoint.
	local spx, spy = px, py
	if u.distraction == true then
		local mx, my = position(ped)
		if mx ~= nil and my ~= nil then spx, spy = mx, my end
	end
	for p, at in shared_hot do
		if sc.threats[p] == nil and is_lead(u)
			and C.time.now - (sc.threat_log_at or -99) >= 2.5 then
			sc.threat_log_at = C.time.now
			local _, on_you = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, ped)
			log("police unit: a threat (" .. (if on_you == true then "attacking you" else "shooting or fighting") .. ")")
		end
		sc.threats[p] = at
		if sc.threat_heat[p] == nil then
			local _, w = call("WEAPON::GET_SELECTED_PED_WEAPON", "h->u32", p)
			if w ~= nil then sc.threat_heat[p] = weapon_heat_of(w) end
		end
	end
	if u.distraction == true then
		-- One sweep per scene every ~0.9 s, run by the lead unit and shared
		-- through the incident: every unit scanning on its own multiplied the
		-- people_near work by the number of units and blew the tick budget.
		if is_lead(u) and (inc == nil or inc.dscan_at == nil or C.time.now - inc.dscan_at >= 0.9) then
			distraction_scan(u, sc, ped, px, py, pz)
		end
		local ds = if inc ~= nil then inc.dscan else nil
		if ds ~= nil then
			for _, t in ds do
				if alive(t.p) then
					sc.threats[t.p] = C.time.now
					sc.threat_heat[t.p] = t.heat
				end
			end
		end
		-- Regular doors around the waypoint: let the shared door pool unlock
		-- and open closed ones (unsupported doors such as sliding track gates
		-- are skipped there and left to the crew's navigation instead).
		if u.polls % 20 == 0 then Doors.request(px, py, pz, 45.0) end
	end
	-- Assault diagnostics: every 10 s say how many targets the unit holds and
	-- what its officers' fight task state is (running / none) and if they fire.
	-- `sc.threats` is keyed by ped handle, so `#sc.threats` is always 0 and this
	-- diagnostic never printed: count the entries instead.
	local held = 0
	for _ in sc.threats do held += 1 end
	if u.distraction == true and OPT.assault ~= false and is_lead(u) and held > 0
		and (sc.assault_dbg_at == nil or C.time.now - sc.assault_dbg_at >= 10.0) then
		sc.assault_dbg_at = C.time.now
		local parts: { string } = {}
		for _, o in u.crew do
			if alive(o) then
				local ok_ts, ts = call("TASK::GET_SCRIPT_TASK_STATUS", "h,u32->i32", o, FIGHT_TASK)
				local _, shooting = call("PED::IS_PED_SHOOTING", "h->b", o)
				-- What it is aimed at and how far: a target 40 m away inside a
				-- building explains a fight task that never fires.
				local tgt = sc.task_target[o]
				local td = "none"
				if tgt ~= nil and alive(tgt) then
					local ox2, oy2 = position(o)
					local tx2, ty2, tz2 = position(tgt)
					if ox2 ~= nil and oy2 ~= nil and tx2 ~= nil and ty2 ~= nil then
						td = string.format("%.0f m%s", dist(ox2, oy2, tx2, ty2),
							if tz2 ~= nil and inside_point(tx2, ty2, tz2) then " inside" else "")
					end
				end
				-- Gun in hand or not: a crew that spawned unarmed fights with
				-- fists against armed gang members and the scene never clears.
				local _, gw = call("WEAPON::GET_BEST_PED_WEAPON", "h,b->u32", o, false)
				-- A given weapon can read 0 here even when owned (see draw_weapon).
				local armed = given_weapon[o] ~= nil
					or (type(gw) == "number" and gw ~= 0 and gw ~= UNARMED_WEAPON)
				local gun = if armed then "gun" else "NO GUN"
				table.insert(parts, string.format("fightTask=%s shooting=%s %s target=%s",
					tostring(if ok_ts then ts else "?"), tostring(shooting), gun, td))
			end
		end
		log(string.format("police unit: assault debug: %d threat(s), %s", held, table.concat(parts, "; ")))
	end
	-- A threat is kept while alive and near the scene's anchor or any officer
	-- of the same scene. Officer positions are read once per poll, not once per
	-- threat (the shared list can hold dozens of people in a crowd and each
	-- native call is costly).
	local cop_pos: { { number } } = {}
	for _, v in C.units_in(u.incident, "police") do
		if v.phase == "out" then
			for _, o in v.crew do
				if alive(o) then
					local ox, oy = position(o :: string)
					if ox ~= nil and oy ~= nil then table.insert(cop_pos, { ox, oy }) end
				end
			end
		end
	end
	local far_m = if u.distraction == true then DISTRACTION_FAR_M else THREAT_FAR_M
	local function near_unit(x: number, y: number): boolean
		if dist(x, y, px, py) <= far_m then return true end
		for _, cp in cop_pos do
			if dist(cp[1], cp[2], x, y) <= far_m then return true end
		end
		return false
	end
	local list: { string } = {}
	local list_pos: { [string]: { number } } = {}
	shared_hot[ped] = nil
	for p, at in sc.threats do
		if p == ped then sc.threats[p] = nil continue end
		local x, y, z = position(p)
		local gone = not alive(p)
		if gone or x == nil or y == nil or not near_unit(x, y) or C.time.now - at > THREAT_COOL_S then
			sc.threats[p] = nil
			if sc.drawn[p] ~= nil then
				sc.drawn[p] = nil
				if valid(p) then call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", p, false) end
			end
			-- An assault waypoint re-acquires everyone in the area on the next
			-- sweep, so a threat that merely cooled off needs no "last seen"
			-- anchor: pushing one filled the search queue with dead ends and the
			-- officers went looking instead of fighting the crowd in front of them.
			if not gone and x ~= nil and y ~= nil and not (u.distraction == true and OPT.assault ~= false) then
				table.insert(sc.anchors, { x, y, z or pz })
				if #sc.anchors > 8 then table.remove(sc.anchors, 1) end
				push_lead(u, x, y, z or pz, "suspect last seen", p)
			end
			if is_lead(u) then
				if gone then
					log("police unit: a threat dealt with")
				else
					-- Why it went: without this the log only said "lost" and the
					-- difference between "ran 80 m off" and "stopped fighting"
					-- was invisible.
					log(string.format("police unit: a threat lost (%s, %.0f m from the scene)",
						if x == nil or y == nil then "no position"
						elseif not near_unit(x, y) then "out of reach"
						else string.format("not fighting for %.0f s", THREAT_COOL_S),
						if x ~= nil and y ~= nil then dist(x, y, px, py) else -1.0))
				end
			end
		else
			table.insert(list, p)
			list_pos[p] = { x :: number, y :: number, z = (z or pz) :: number }
		end
	end
	-- A crowd around a waypoint can put dozens of threats in the shared list at
	-- once: each unit only works its nearest ten this poll (the rest stay in
	-- sc.threats for later), keeping the per-tick work small.
	if #list > 10 then
		table.sort(list, function(a: string, b: string): boolean
			local pa, pb = list_pos[a], list_pos[b]
			return dist(pa[1], pa[2], px, py) < dist(pb[1], pb[2], px, py)
		end)
		for i = #list, 11, -1 do list[i] = nil end
	end
	-- Firepower call for a wanted player: compare the player's firepower (heat
	-- of the weapon in hand, +1 while firing) with the combined heat of the
	-- other live threats. The crew only switches to the player when he is at
	-- least as dangerous as everyone else left, or when nobody else is left.
	if sc.player_assault == true then
		local arms = 0.0
		for _, p in list do arms += sc.threat_heat[p] or 0.8 end
		local _, pw = call("WEAPON::GET_SELECTED_PED_WEAPON", "h->u32", ped)
		local pheat = if type(pw) == "number" then math.max(weapon_heat_of(pw), 1.2) else 1.2
		local _, pshoot = call("PED::IS_PED_SHOOTING", "h->b", ped)
		if pshoot == true then pheat += 1.0 end
		sc.player_ok = (#list == 0) or (pheat >= arms)
	end
	-- Weapons in hand when a fight is on: scripted patrol officers spawn with
	-- the gun holstered, so the combat task alone left them empty-handed. Draw
	-- the best weapon once at the first fight and re-ensure it now and then.
	if u.svc.key == "police" and u.role ~= "air" and u.role ~= "tank" and #list > 0 then
		local first = not sc.drawn_weapons
		if first then
			sc.drawn_weapons = true
			if is_lead(u) and u.distraction ~= true then log("police unit: weapons out, engaging") end
		end
		for _, o in u.crew do
			if alive(o) and (first or u.polls % 8 == 0) then
				draw_weapon(o :: string, u.role == "swat" or u.role == "noose")
			end
		end
	end
	if sc.player_assault == true and #list == 0 then
		local self_busy = false
		for _, o in u.crew do
			if alive(o) and self_target(sc, o :: string, ped, spx, spy) then
				task_self_def(sc, o :: string, ped)
				self_busy = true
			end
		end
		if self_busy then
			sc.acted, sc.quiet_since = true, C.time.now
			u.doing = "returning fire"
			return true
		end
	end
	-- K9 attached to SWAT/NOOSE: stays with its handler and charges a live
	-- threat only when it is close (within 45 m of the dog and 60 m of the
	-- handler); otherwise it follows the handler. The old version only ever
	-- gave the follow task when the threat list was empty, so while a fight was
	-- on (or the dog was spawned in water) it stood still.
	if u.k9 ~= nil and valid(u.k9) and alive(u.k9) then
		local dog = u.k9 :: string
		local handler = nil
		for _, o in u.crew do
			if alive(o) then handler = o :: string; break end
		end
		local dx, dy = position(dog)
		local hx, hy = nil, nil
		if handler ~= nil then hx, hy = position(handler) end
		local best, best_d = nil, math.huge
		if #list > 0 and dx ~= nil and dy ~= nil then
			for _, p in list do
				local x, y = position(p)
				if x ~= nil and y ~= nil then
					local d = dist(dx, dy, x, y)
					if d < best_d then best, best_d = p, d end
				end
			end
		end
		local charge = best ~= nil and dx ~= nil and dy ~= nil and hx ~= nil and hy ~= nil
			and best_d <= 45.0 and dist(dx, dy, hx, hy) <= 60.0
		if charge then
			if C.time.now - (sc.k9_at or -99.0) >= 2.0 then
				sc.k9_at = C.time.now
				call("TASK::TASK_COMBAT_ANIMAL_CHARGE_PED", "h,h,i32,i32->", dog, best, 0, 0)
			end
		elseif handler ~= nil and C.time.now - (sc.k9_at or -99.0) >= 2.5 then
			sc.k9_at = C.time.now
			call("TASK::TASK_GO_TO_ENTITY", "h,h,i32,f32,f32->", dog, handler, -1, 1.5, 3.0)
		end
	end
	if #list == 0 then
		local dt = math.clamp(C.time.now - (sc.heat_at or C.time.now), 0.0, 2.0)
		sc.heat_at = C.time.now
		sc.heat = math.max(0.0, (sc.heat or 0.0) - HEAT_COOL * dt)
		sc.pressed_s = math.max(0.0, (sc.pressed_s or 0.0) - dt)
		if sc.had_threat then
			sc.had_threat = false
			sc.search_from = C.time.now -- lost them: search again from where they were last seen
			if is_lead(u) then log("police unit: searching for the ones that got away") end
		end
		-- Suspects fled: the director keeps the chase alive by splitting off
		-- what is needed instead of closing the scene - one helicopter to
		-- track them from the air if none is up, and one patrol car if fewer
		-- than two ground units remain. The normal scene response is not
		-- called with nobody shooting.
		if is_lead(u) and u.incident ~= nil then
			local fleeing = 0
			for _, l in u.incident.leads do
				if C.time.now - l.at <= 75.0 and string.find(l.kind, "suspect") ~= nil then fleeing += 1 end
			end
			if fleeing > 0 then
				local air_n, ground_n, patrol_n = 0, 0, 0
				for _, v in C.units_in(u.incident, "police") do
					if v.phase ~= "gone" and v.phase ~= "leave" then
						if v.role == "air" then
							air_n += 1
						elseif v.role ~= "tank" then
							ground_n += 1
							if v.role ~= "swat" and v.role ~= "noose" then patrol_n += 1 end
						end
					end
				end
				u.incident.director = u.incident.director or Dir.new()
				local plan = Dir.step(u.incident.director, {
					now = C.time.now, dt = 0.5, shooters = 0, fleeing = fleeing,
					ground = ground_n, patrol_cars = patrol_n, air_cars = air_n, cops = 0, heat = sc.heat or 0.0,
					john_wick = OPT.john_wick == true,
				})
				if plan.event ~= nil then log("police unit: " .. plan.event) end
				if plan.air then
					sc.air_at = C.time.now
					M.send_extra("air", nil, u.incident)
				elseif plan.patrol then
					sc.backup_at = C.time.now
					M.send_extra("backup", nil, u.incident)
				end
			end
		end
		-- A named suspect from a bystander report (hit-and-run driver,
		-- carjacker): move in and arrest them before the normal search.
		if wanted_poll(u, sc, inc, px, py, pz) then return true end
		-- Armed suspects around the caller: move in and clear them instead of
		-- waiting for them to shoot first.
		local suspects: { string } = {}
		for p, at in shared_suspects do
			if alive(p) and sc.threats[p] == nil then
				local x, y = position(p)
				if x ~= nil and y ~= nil and dist(x, y, px, py) <= 60.0 and C.time.now - at <= 8.0 then
					table.insert(suspects, p)
				end
			end
		end
		if #suspects > 0 and u.distraction ~= true then
			if is_lead(u) and (sc.suspect_at == nil or C.time.now - sc.suspect_at >= 10.0) then
				sc.suspect_at = C.time.now
				log(string.format("police unit: %d armed suspect(s) near the caller, moving in", #suspects))
			end
			for ci, o in u.crew do
				if alive(o) then
					local ox, oy = position(o :: string)
					local best, best_d = nil, math.huge
					if #suspects > 1 then
						best = suspects[((ci - 1) % #suspects) + 1]
					else
						for _, p in suspects do
							local x, y = position(p)
							if ox ~= nil and oy ~= nil and x ~= nil and y ~= nil then
								local d = dist(ox, oy, x, y)
								if d < best_d then best, best_d = p, d end
							end
						end
					end
					if best ~= nil then
						local w = sc.warn_at[best]
						if w == nil then
							sc.warn_at[best] = C.time.now
							w = C.time.now
							-- Give the suspect a chance to put hands up; firing flips them to combat.
							call("TASK::TASK_HANDS_UP", "h,i32,h,i32,i32->", best, 12000, o :: string, -1, 0)
							if is_lead(u) then
								log("police unit: warning an armed suspect to put the weapon down")
							end
						end
						local every = if C.time.now - w < 8.0 then 3.0 else 5.0
						-- A suspect still standing there 8 s after the warning is not
						-- going to comply: put him in the threat list so the normal
						-- combat loop takes over, instead of warning him for the
						-- rest of the scene. That warning loop was the half minute
						-- before the officers did anything on a call to the player.
						if C.time.now - w >= 8.0 and sc.threats[best] == nil then
							sc.threats[best] = C.time.now
							if is_lead(u) and (sc.escalate_at == nil or C.time.now - sc.escalate_at >= 3.0) then
								sc.escalate_at = C.time.now
								log("police unit: an armed suspect did not put the weapon down - engaging")
							end
						end
						if sc.suspect_task[o] == nil or C.time.now - sc.suspect_task[o] >= every then
							sc.suspect_task[o] = C.time.now
							call("AUDIO::STOP_PED_SPEAKING", "h,b->", o :: string, true)
							call("TASK::TASK_ARREST_PED", "h,h->", o :: string, best)
						end
					end
				end
			end
			u.doing = "warning an armed suspect"
			return true
		end
		if C.time.now - sc.search_from < SEARCH_S then
			if pursuit_poll(u, px, py, pz) then
				u.doing = "chasing in the car"
				return true
			end
			search_poll(u, px, py, pz)
			u.doing = if sc.acted then "searching" else "looking around"
			return true
		end
		if sc.acted then u.doing = "securing" end
		return false
	end
	sc.had_threat = true
	sc.acted, sc.quiet_since = true, C.time.now
	u.doing = if #list == 1 then "engaging" else string.format("engaging %d", #list)
	-- Player has no wanted level: idle game-spawned police at the scene are
	-- pushed into the fight once (never re-tasked every few seconds). As soon
	-- as the player has any stars, native police belong to the game's wanted AI.
	if is_lead(u) and u.polls % 4 == 0 then
		sc.enlisted = sc.enlisted or {}
		local wanted_now = wanted_state(ped)
		if wanted_now == 0 then
			for _, p in people_near(px, py, pz, 50.0, ped) do
				if alive(p) and not sc.enlisted[p] then
					local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
					if cop == true then
						local busy = false
						for _, t in list do
							local _, c = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, t)
							if c == true then busy = true; break end
						end
						if not busy then
							local bx, by = position(p)
							local best, best_d = nil, math.huge
							if bx ~= nil and by ~= nil then
								for _, t in list do
									local tx, ty = position(t)
									if tx ~= nil and ty ~= nil then
										local d = dist(bx, by, tx, ty)
										if d < best_d then best, best_d = t, d end
									end
								end
							end
							if best ~= nil then
								sc.enlisted[p] = true
								log("police unit: an idle game police officer was sent at the shooters")
								call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", p, false)
								call("AUDIO::STOP_PED_SPEAKING", "h,b->", p, true)
								call("TASK::TASK_COMBAT_PED", "h,h,u32,i32,i32,i32->", p, best, COMBAT_FLAGS, COMBAT_THREAT, COMBAT_DURATION, 0)
							end
						end
					end
				end
			end
		end
	end
	-- Game-spawned police are left entirely to the game's own AI: Shrike only
	-- controls its own Lua units and never rewrites native police tasks.
	-- The attackers turn on the officers near them (they kept on at you).
	for _, p in list do
		local _, on_you = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, ped)
		if on_you == true and C.time.now - (sc.drawn[p] or -99) >= DRAW_AGAIN_S then
			local x, y = position(p)
			local best, best_d = nil, DRAW_M
			for _, v in C.units_in(u.incident, "police") do
				if v.phase == "out" then
					for _, o in v.crew do
						local ox, oy = position(o or "")
						if alive(o) and ox ~= nil and oy ~= nil and x ~= nil and y ~= nil and dist(ox, oy, x, y) < best_d then
							best, best_d = o, dist(ox, oy, x, y)
						end
					end
				end
			end
			if best ~= nil then
					if x ~= nil and y ~= nil then push_lead(u, x, y, pz, "suspect firing at officers", p) end
				if sc.drawn[p] == nil and is_lead(u)
					and C.time.now - (sc.turned_log_at or -99) >= 3.0 then
					sc.turned_log_at = C.time.now
					log("police unit: an attacker turned on the officers")
				end
				sc.drawn[p] = C.time.now
				-- Their own reactions off, so they keep to the officer rather than going back to you.
				call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", p, true)
				call("TASK::TASK_COMBAT_PED", "h,h,u32,i32,i32,i32->", p, best, COMBAT_FLAGS, COMBAT_THREAT, COMBAT_DURATION, 0)
			end
		end
	end
	-- Dispatch heat: what the fight weighs right now, and the tiers it calls.
	if is_lead(u) then
		local dt = math.clamp(C.time.now - (sc.heat_at or C.time.now), 0.0, 2.0)
		sc.heat_at = C.time.now
		local down, hurt, cops = 0, 0, 0
		for _, v in C.units_in(u.incident, "police") do
			if v.phase ~= "gone" then
				for _, o in v.crew do
					cops += 1
					if not alive(o) then
						down += 1
						sc.hurt_at = C.time.now
					else
						local h, m = health(o :: string)
						if h ~= nil and m ~= nil then
							local prev = sc.officer_hp[o]
							if prev ~= nil and h < prev - 1 then sc.hurt_at = C.time.now end -- taking hits now
							sc.officer_hp[o] = h
							local share = h / m
							if share < 0.5 then down += 1
							elseif share < 0.8 then hurt += 1 end
						end
					end
				end
			end
		end
		-- Medics and firefighters hurt or killed in this scene count as a
		-- heinous offence: the fight is no longer just a gang shootout.
		local med_down, med_hurt = 0, 0
		for _, key in { "ems", "fire" } do
			for _, v in C.units_in(u.incident, key) do
				if v.phase ~= "gone" then
					for _, o in v.crew do
						if o ~= nil then
							if not alive(o) then
								med_down += 1
							else
								local h, m = health(o :: string)
								if h ~= nil and m ~= nil and m > 0 then
									local share = h / m
									if share < 0.5 then med_down += 1
									elseif share < 0.8 then med_hurt += 1 end
								end
							end
						end
					end
				end
			end
		end
		if med_down > 0 then
			local inc_m = u.incident
			if inc_m ~= nil and (inc_m.med_log_at == nil or C.time.now - inc_m.med_log_at >= 10.0) then
				inc_m.med_log_at = C.time.now
				log(string.format("police unit: a medic or firefighter is down (%d down, %d hurt): treating it as a major offence", med_down, med_hurt))
			end
		end
		local patrol_cars, patrol_alive, heavy_cars, dead_heavies, air, alive_cops = 0, 0, 0, 0, 0, 0
		for _, v in C.units_in(u.incident, "police") do
			if v.phase ~= "gone" and v.phase ~= "leave" then
				local n = 0
				for _, o in v.crew do
					if alive(o) then n += 1 end
				end
				alive_cops += n
				if v.role == "air" then
					air += 1
				elseif v.role == "tank" then
					-- The tank is an optional last resort and not part of the ground pool.
				elseif v.role == "swat" or v.role == "noose" then
					heavy_cars += 1
					-- Only a van whose crew has actually been created and is all
					-- down counts as dead; a unit still loading has an empty crew
					-- table and was being counted as dead, which made the
					-- director send a second double wave at once.
					if n == 0 and #v.crew > 0 then dead_heavies += 1 end
				else
					patrol_cars += 1
					patrol_alive += n
				end
			end
		end
		-- A heavy van whose crew is all down no longer occupies an active slot,
		-- so the second heavy wave can replace it instead of being blocked.
		local ground = patrol_cars + heavy_cars - dead_heavies
		local hit_now = C.time.now - (sc.hurt_at or -99) <= 8.0 -- hurt this recently counts as pinned
		local arms = 0.0
		for _, p in list do arms += sc.threat_heat[p] or 0.8 end
		local crowd = 0
		for _, p in people_near(px, py, pz, 25.0, ped) do
			if sc.threats[p] == nil then
				local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
				if cop ~= true then crowd += 1 end
			end
		end
		if (hit_now and hurt > 0) or down > 0 then sc.pressed_s = (sc.pressed_s or 0.0) + dt end
		-- If the only trouble is the player himself (assaulting the officers,
		-- wanted stars, no armed suspects around), this is a normal wanted
		-- matter: the game's own police handle the player, and Shrike does not
		-- call SWAT, NOOSE, a tank or a helicopter after a 2-star player.
		local wanted_now = wanted_state(ped)
		-- John Wick mode: the game's own police are blocked at spawn, so Shrike
		-- handles a wanted player itself. The wanted player counts as extra
		-- shooters (one per star) with firepower, so the director escalates
		-- patrol -> SWAT -> NOOSE with the wanted level instead of stopping at
		-- "the game handles it".
		local jw_wanted = if OPT.john_wick == true and sc.player_assault == true and wanted_now > 0
			then math.max(1, wanted_now) else 0
		local player_only = (OPT.john_wick ~= true) and (#list == 0 and (sc.player_assault == true or wanted_now > 0))
		local shooter_n = #list + jw_wanted
		local arms_n = arms + jw_wanted * 1.2
		local gain = 0.0
		if player_only then
			if not sc.player_only_logged then
				sc.player_only_logged = true
				log(string.format("police unit: the player attacked the officers (wanted %d): the game handles it, no heavy support", wanted_now))
			end
			sc.heat = math.max(0.0, (sc.heat or 0.0) - HEAT_COOL * dt)
		else
			gain = 1.0 + 0.6 * #list + arms + (if hit_now then 0.3 * hurt else 0.0) + 2.0 * down
				+ 3.0 * med_down + 1.0 * med_hurt
				+ (if jw_wanted > 0 then jw_wanted * 1.5 else 0.0)
				+ (if #list > math.max(cops - down, 1) then 1.5 else 0.0)
				+ (if crowd >= 3 then 0.5 else 0.0)
				+ (if (sc.pressed_s or 0.0) >= 5.0 then 0.5 else 0.0)
			sc.heat = math.min(HEAT_ALL, (sc.heat or 0.0) + gain * dt)
		end
		local heat = sc.heat :: number
		-- The suspect closest to you is the target handed to the game's LAW dispatch.
		local tgt, tgt_d = nil, math.huge
		for _, p in list do
			local x, y = position(p)
			if x ~= nil and y ~= nil then
				local d = dist(x, y, px, py)
				if d < tgt_d then tgt, tgt_d = p, d end
			end
		end
		-- Director (lib/director): sizes the response to the live fight instead
		-- of fixed pools - patrol cars and SWAT/NOOSE vans scale with the number
		-- of shooters and their firepower, waves are spaced, air and the tank
		-- come when the pressure justifies them, and after a wipe the next wave
		-- holds to regroup and goes in together.
		if not player_only and inc ~= nil and inc.evading ~= true then
			inc.director = inc.director or Dir.new()
			local fleeing = 0
			for _, l in inc.leads do
				if C.time.now - l.at <= 75.0 and string.find(l.kind, "suspect") ~= nil then fleeing += 1 end
			end
			local plan = Dir.step(inc.director, {
				now = C.time.now, dt = dt, shooters = shooter_n, arms = arms_n, down = down, hurt = hurt,
				med_down = med_down, med_hurt = med_hurt,
				heat = heat, cops = alive_cops, patrol_cars = patrol_cars, heavy_cars = heavy_cars,
				dead_heavies = dead_heavies, ground = ground, air_cars = air, fleeing = fleeing, tank_ok = OPT.tank == true,
				john_wick = OPT.john_wick == true,
			})
			if plan.event ~= nil then log("police unit: " .. plan.event) end
			local ground_max = if OPT.john_wick == true then Dir.CONFIG.john_wick_max_ground else Dir.CONFIG.max_ground
			if plan.heavy then
				local batch = plan.heavy_count or 1
				sc.heavy_waves = plan.wave
				sc.heavy_at = C.time.now
				sc.swat_at = C.time.now
				sc.heavy_role = plan.heavy_role
				log(string.format("police unit: pressure %.0f (%d shooters, %.1f arms, %d down): %s requested, heavy wave %d (%d van%s, vans %d/%d, ground %d/%d, cops %d)",
					plan.pressure, shooter_n, arms_n, down, if plan.heavy_role == "noose" then "NOOSE heavy unit" else "SWAT",
					plan.wave, batch, if batch == 1 then "" else "s", (plan.heavy_alive or 0) + batch, plan.heavy_target,
					ground, ground_max, alive_cops))
				for _ = 1, batch do M.send_extra(plan.heavy_role, tgt, u.incident) end
			elseif plan.patrol then
				sc.backup_at = C.time.now
				log(string.format("police unit: pressure %.0f (%d shooters, %.1f arms, %d down): a patrol car requested (ground %d/%d, cops %d)",
					plan.pressure, shooter_n, arms_n, down, ground, ground_max, alive_cops))
				M.send_extra("backup", tgt, u.incident)
			elseif plan.tank then
				sc.tank_at = C.time.now
				log(string.format("police unit: pressure %.0f (%d shooters, %.1f arms, %d down): tank requested (Tank support is on)",
					plan.pressure, #list, arms, down))
				M.send_extra("tank", tgt, u.incident)
			end
			if plan.air then
				sc.air_at = C.time.now
				log(string.format("police unit: pressure %.0f: air support requested", plan.pressure))
				M.send_extra("air", tgt, u.incident)
			end
		end
		if sc.tank_at ~= nil and C.time.now - sc.tank_at < 6 then
			u.doing = "tank called"
		elseif sc.swat_at ~= nil and C.time.now - sc.swat_at < 6 then
			u.doing = if sc.heavy_role == "noose" then "NOOSE called" else "SWAT called"
		elseif sc.backup_at ~= nil and C.time.now - sc.backup_at < 6 then
			u.doing = "backup called"
		end
	end
	-- With live threats, every officer fights; searching buildings only starts
	-- in the #list == 0 branch above once the shooting is over.
	sc.searcher = sc.searcher or {}
	sc.task_target = sc.task_target or {}
	sc.walk_at = sc.walk_at or {}
	-- Assault: the targets are ordinary peds who have no reason to treat the
	-- officers as enemies - they stand there or keep strolling while the cops
	-- point guns and shout, and the fight task never turns into a shooting.
	-- Make the nearest targets actually respond: hate relationship with an
	-- officer and a combat task back at that officer (an armed gang member
	-- opens fire, an unarmed one swings), so the officers' fight task has a
	-- real opponent and goes live.
	if u.distraction == true and OPT.assault ~= false and #list > 0
		and (sc.provoke_at == nil or C.time.now - sc.provoke_at >= 2.0) then
		sc.provoke_at = C.time.now
		local officer_ped = nil
		for _, o in u.crew do
			if alive(o) then officer_ped = o :: string; break end
		end
		if officer_ped ~= nil and officer_ped ~= ped then
			for k = 1, math.min(#list, Dir.mark_cap(u.incident ~= nil and u.incident.director or nil)) do
				local p = list[k]
				if p ~= ped and p ~= officer_ped then
					mark_hostile(p, ped, officer_ped)
					local _, c = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, officer_ped)
					if c ~= true then
						call("TASK::TASK_COMBAT_PED", "h,h,u32,i32,i32,i32->", p, officer_ped, 0, 16, -1, 0)
					end
				end
			end
		end
	end
	local ncrew = #u.crew
	local engage_slots = ncrew
	local searchers: { [string]: boolean } = {}
	local searchers_n = 0
	for i, o in u.crew do
		if alive(o) then
			local ok = o :: string
			local in_fight = false
			for _, p in list do
				local _, c = call("PED::IS_PED_IN_COMBAT", "h,h->b", ok, p)
				if c == true then in_fight = true; break end
			end
			local self_now = self_target(sc, ok, ped, spx, spy)
			-- Assault at a building: a target inside a walled yard or behind a
			-- closed gate leaves the officer standing at the wall with a fight
			-- task that never fires (and the target list never empties, so the
			-- unit never started searching either). After a few seconds of that
			-- without being in a fight, send the officer in to search instead:
			-- the search pass walks it to the doors and interior spots, and it
			-- goes back to fighting as soon as it sees someone.
			local stuck_search = false
			if u.distraction == true and OPT.assault ~= false and not self_now and not in_fight then
				local ok_ts, ts = call("TASK::GET_SCRIPT_TASK_STATUS", "h,u32->i32", ok, FIGHT_TASK)
				local running = ok_ts and type(ts) == "number" and ts <= 2
				local quiet_for = C.time.now - (sc.shot_at[ok] or -99)
				local since_task = C.time.now - (sc.tasked[ok] or -99)
				-- An officer walking in to a target inside a building is busy on
				-- purpose (the combat task cannot open doors): it has no fight
				-- task and fires nothing, which is exactly what the stall rule
				-- looks for. Counting that as a stall sent it off searching, the
				-- search cleared its walk task and it never reached the target.
				local walking_in = C.time.now - (sc.walk_at[ok] or -99) < 6.0
				if not walking_in and ((not running and since_task >= 5.0) or quiet_for >= STALL_S) then
					sc.assault_stall = sc.assault_stall or {}
					sc.assault_stall[ok] = sc.assault_stall[ok] or C.time.now
					if C.time.now - sc.assault_stall[ok] >= 4.0 then stuck_search = true end
				else
					if sc.assault_stall ~= nil then sc.assault_stall[ok] = nil end
				end
			else
				if sc.assault_stall ~= nil then sc.assault_stall[ok] = nil end
			end
			if self_now then
				task_self_def(sc, ok, ped)
			elseif (i > engage_slots and not in_fight) or stuck_search then
				searchers[ok] = true
				searchers_n += 1
				if not sc.searcher[ok] then
					sc.searcher[ok] = true
					sc.spot[ok] = nil -- turn from the fight to a search spot right away
					if stuck_search then
						-- Drop the stalled combat task so the search walk takes over.
						sc.task_target[ok] = nil
						sc.tasked[ok] = nil
						call("TASK::CLEAR_PED_TASKS", "h,b->", ok, false)
					end
				end
			else
				if sc.searcher[ok] then
					sc.searcher[ok] = nil
					sc.spot[ok] = nil
				end
				local ox, oy, oz = position(ok)
				local best, best_d = nil, math.huge
				local cands: { { p: string, d: number } } = {}
				for _, p in list do
					local tp = list_pos[p]
					if ox ~= nil and oy ~= nil and tp ~= nil then
						local d = dist(ox, oy, tp[1], tp[2])
						table.insert(cands, { p = p, d = d })
						if d < best_d then best, best_d = p, d end
					end
				end
				-- Spread officers across different threats instead of all piling on
				-- one, but keep an officer's target while it is still an active
				-- threat: swapping as threats jostle re-issues the combat task and
				-- the officer never gets to fire.
				local keep = sc.task_target[ok]
				if keep ~= nil and sc.threats[keep] ~= nil then
					best = keep
				elseif #cands > 1 then
					table.sort(cands, function(a: any, b: any): boolean return a.d < b.d end)
					best = cands[((i - 1) % #cands) + 1].p
				end
				if best == ped then best = nil end
				if best ~= nil then
					local _, shooting = call("PED::IS_PED_SHOOTING", "h->b", o)
					if shooting == true then sc.shot_at[o] = C.time.now end
					local tp = list_pos[best]
					-- Assault: a target inside a building (the waypoint is in one)
					-- cannot be reached by TASK_COMBAT_PED, which has no path
					-- through doors - the officer just circles the outside walls.
					-- Walk to the target's exact 3D spot with the game's own
					-- navigation (it opens/uses doors, gates and stairs), and let
					-- the fight task take over once close or already in combat.
					local inside_t = u.distraction == true and OPT.assault ~= false
						and tp ~= nil and tp[3] ~= nil and inside_point(tp[1], tp[2], tp[3])
					-- Even if the target is "in combat" with the officer (they can
					-- be flagged that way through a wall or after one shot at the
					-- doorway), TASK_COMBAT_PED will not walk through the door: the
					-- officer stands outside aiming at the wall. While the officer
					-- itself is still outside the building, walk in with the game's
					-- navigation regardless of the fight flag; fight once inside.
					local officer_in = inside_t and ox ~= nil and oy ~= nil
						and inside_point(ox, oy, oz or tp[3])
					if inside_t and not officer_in
						and (ox == nil or oy == nil or dist(ox, oy, tp[1], tp[2]) > 4.0) then
						if C.time.now - (sc.tasked[o] or -99) >= 2.0 then
							sc.tasked[o] = C.time.now
							sc.walk_at[o] = C.time.now -- walking in, not a stalled fight (see stuck_search)
							sc.task_target[o] = nil
							call("AUDIO::STOP_PED_SPEAKING", "h,b->", o, true)
							-- Ask for the doors at the officer's own feet: the doorway
							-- that blocks the way in is that one, not the ones the
							-- waypoint sweep happened to open 40 m away.
							Doors.request(ox or tp[1], oy or tp[2], (oz or tp[3]) - 1.0, 10.0)
							call("TASK::TASK_GO_TO_COORD_ANY_MEANS", "h,v3,f32,h,b,u32,f32->", o, tp[1], tp[2], tp[3], 1.8, EMPTY_HANDLE, false, 0, -1.0)
						end
					else
						local ok_ts, ts = call("TASK::GET_SCRIPT_TASK_STATUS", "h,u32->i32", o, FIGHT_TASK)
						local fight_running = ok_ts and type(ts) == "number" and ts <= 2
						local since = C.time.now - (sc.tasked[o] or -99)
						-- Again when: the target changed, no combat task is running,
						-- or the running one stalled (nothing fired for STALL_S).
						-- Never re-issue a running task on the same target: that
						-- restarts it and the AI never gets to aim and fire (the
						-- trainer's fighter tick does the same check with task 21).
						local stalled = since >= STALL_S and C.time.now - (sc.shot_at[o] or -99) >= STALL_S
						local retarget = sc.task_target[o] ~= best
						if retarget or (not fight_running and since >= ENGAGE_AGAIN_S)
							or (fight_running and stalled and since >= RETARGET_S) then
							sc.tasked[o] = C.time.now
							sc.task_target[o] = best
							call("AUDIO::STOP_PED_SPEAKING", "h,b->", o, true)
							-- Native combat task handles cover, firing and closing in;
							-- the old aiming-walk task often advanced without shooting.
							call("TASK::TASK_COMBAT_PED", "h,h,u32,i32,i32,i32->", o, best, COMBAT_FLAGS, COMBAT_THREAT, COMBAT_DURATION, 0)
						end
					end
				end
			end
		end
	end
	if searchers_n > 0 then
		if is_lead(u) and not sc.split_logged then
			sc.split_logged = true
			log("police unit: some officers search while the others keep fighting")
		end
		search_poll(u, px, py, pz, searchers)
		u.doing = if #list == 1 then "engaging + searching" else string.format("engaging %d + searching", #list)
	end
	if sc.player_assault == true then
		for _, o in u.crew do
			if alive(o) and self_target(sc, o :: string, ped, spx, spy) then
				task_self_def(sc, o :: string, ped)
			end
		end
	end
	return true
end

P.police_poll = police_poll
local bystander_seen: { [string]: number } = {}
local bystander_called: { [string]: number } = {}
local carjack_driver: { [string]: string } = {}
local carjack_at: { [string]: number } = {}
local burning_called: { [string]: number } = {}
local incident_at = -99.0
local melee_fight: any = nil
local veh_track: { [string]: { x: number, y: number, spd: number, at: number } } = {}

local function vehicle_near(x: number, y: number, z: number, r: number): string?
	for v in near(VEHICLES, x, y, z, r) do
		local vx, vy = position(v)
		if vx ~= nil and vy ~= nil and dist(vx, vy, x, y) <= r then return v :: string end
	end
	return nil
end

-- Remember how fast each nearby vehicle is moving: used to tell which car
-- caused a bad crash (the one that was moving fast, or the other driver).
local function track_vehicles(px: number, py: number, pz: number, now: number)
	for v in near(VEHICLES, px, py, pz, 45.0) do
		local x, y = position(v)
		if x ~= nil and y ~= nil then
			local prev = veh_track[v]
			local spd = 0.0
			if prev ~= nil then
				local dt = now - prev.at
				spd = if dt > 0.05 then dist(x, y, prev.x, prev.y) / dt else prev.spd
			end
			veh_track[v] = { x = x, y = y, spd = spd, at = now }
		end
	end
	for v, t in veh_track do
		if now - t.at > 4.0 or not valid(v) then veh_track[v] = nil end
	end
end

-- Who caused a bad crash: the driver of another vehicle near the victim. The
-- game tells which vehicle last damaged the victim; a vehicle that was moving
-- fast is the next clue. The victim's own car, police and the player are
-- never suspects, and with no evidence nobody is named.
local function crash_suspect(victim: string, ped: string, pz: number, now: number): string?
	local x, y = position(victim)
	if x == nil or y == nil then return nil end
	local best, best_score = nil, 0.0
	for v in near(VEHICLES, x, y, pz, 25.0) do
		local _, in_v = call("PED::IS_PED_SITTING_IN_VEHICLE", "h,h->b", victim, v)
		local vx, vy = position(v)
		if in_v ~= true and vx ~= nil and vy ~= nil and dist(vx, vy, x, y) <= 25.0 then
			local okd, drv = call("VEHICLE::GET_PED_IN_VEHICLE_SEAT", "h,i32->h", v, -1)
			if okd and valid(drv) and alive(drv) and drv ~= victim and drv ~= ped then
				local d = drv :: string
				local _, cop = call("PED::_IS_PED_A_COP", "h->b", d)
				if cop ~= true then
					local _, damaged = call("ENTITY::_IS_ENTITY_LAST_DAMAGED_BY_ENTITY", "h,h,b,b->b", victim, v, false, false)
					local tr = veh_track[v]
					local fast = tr ~= nil and tr.spd >= 6.0
					if damaged == true or fast then
						local score = 1.0
						if damaged == true then score += 10.0 end
						if fast then score += math.min(tr.spd, 25.0) * 0.3 end
						score -= dist(vx, vy, x, y) * 0.05
						if score > best_score then best, best_score = d, score end
					end
				end
			end
		end
	end
	return best
end

-- Did the player's own vehicle cause this crash? The player is never named as
-- a suspect; with the crash exemption on, their crashes are not reported at all.
local function player_caused_crash(victim: string, ped: string, pz: number): boolean
	local x, y = position(victim)
	if x == nil or y == nil then return false end
	for v in near(VEHICLES, x, y, pz, 25.0) do
		local okd, drv = call("VEHICLE::GET_PED_IN_VEHICLE_SEAT", "h,i32->h", v, -1)
		if okd and valid(drv) and drv == ped then
			local _, damaged = call("ENTITY::_IS_ENTITY_LAST_DAMAGED_BY_ENTITY", "h,h,b,b->b", victim, v, false, false)
			local tr = veh_track[v]
			if damaged == true or (tr ~= nil and tr.spd >= 6.0) then return true end
		end
	end
	return false
end

-- A passer-by (or the player's neighbours) sees an unarmed NPC beating the
-- player. Only VISE-verified natives are used: last-damage attribution,
-- IS_PED_IN_COMBAT / IS_PED_ARMED and GET/SET_PLAYER_WANTED_LEVEL.
local GUN_FLAG = 4

local function melee_tick(ped: string, px: number, py: number, pz: number, wanted_now: number): any
	local now = C.time.now
	local _, in_veh = call("PED::IS_PED_IN_ANY_VEHICLE", "h,b,b,b->b", ped, false, true, false)
	local _, armed = call("WEAPON::IS_PED_ARMED", "h,i32->b", ped, 7)
	local player_armed = armed == true
	-- Drawing a weapon or getting into a car ends the unarmed self-defence
	-- exemption immediately; the game's wanted system takes over from there.
	if player_armed or in_veh == true then
		melee_fight = nil
		return nil
	end
	if melee_fight ~= nil then
		local p = melee_fight.p
		local x, y = position(p)
		local d = if x ~= nil and y ~= nil then dist(x, y, px, py) else 999.0
		local _, fighting = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, ped)
		if not alive(p) or d > 25.0 or (now - melee_fight.last_hit > 4.0 and fighting ~= true) then
			melee_fight = nil
		else
			local _, hurt_you = call("ENTITY::_IS_ENTITY_LAST_DAMAGED_BY_ENTITY", "h,h,b,b->b", ped, p, false, false)
			if hurt_you == true then melee_fight.last_hit = now end
		end
	end
	if melee_fight == nil and not player_armed and in_veh ~= true then
		for _, p in people_near(px, py, pz, 15.0, ped) do
			if alive(p) and p ~= ped then
				local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
				if cop ~= true then
					local _, gun = call("WEAPON::IS_PED_ARMED", "h,i32->b", p, GUN_FLAG)
					local _, shooting = call("PED::IS_PED_SHOOTING", "h->b", p)
					local _, hurt_you = call("ENTITY::_IS_ENTITY_LAST_DAMAGED_BY_ENTITY", "h,h,b,b->b", ped, p, false, false)
					local _, you_hurt = call("ENTITY::_IS_ENTITY_LAST_DAMAGED_BY_ENTITY", "h,h,b,b->b", p, ped, false, false)
					if gun ~= true and shooting ~= true and hurt_you == true and you_hurt ~= true then
						melee_fight = { p = p, start = now, last_hit = now, baseline = wanted_now,
							called = false, enlisted = {}, cleared_at = nil }
						log("police unit: an unarmed passer-by is beating you up; watching for 2.5 s")
						break
					end
				end
			end
		end
	end
	if melee_fight == nil then return nil end
	-- Pure unarmed self-defence only: the fight must have started at 0 stars
	-- and the player must still be unarmed on foot. 2+ stars, guns and cars
	-- are left entirely to the game's wanted system.
	if melee_fight.baseline == 0 and not player_armed and in_veh ~= true
		and wanted_now == 1 and now - (melee_fight.cleared_at or -99.0) >= 1.0 then
		melee_fight.cleared_at = now
		call("PLAYER::SET_PLAYER_WANTED_LEVEL", "h,i32->", ped, 0)
		log("police unit: the 1-star fight was unarmed self-defence; warning cleared")
	end
	return melee_fight
end

-- A passer-by near an armed stranger on the street calls 911 after a moment.
function P.bystander_tick(ped: string, px: number, py: number, pz: number)
	-- Setting: bystander reports off means only calls you make bring units out.
	if not OPT.bystander then return end
	local wanted_now = wanted_state(ped)
	local mf = melee_tick(ped, px, py, pz, wanted_now)
	-- A police scene close to the player handles its own bystander reports;
	-- a scene in another area does not silence reports where the player is.
	for _, v in C.units_in(nil, "police") do
		if v.phase ~= "gone" then
			local ax, ay = px, py
			if v.site ~= nil then ax, ay = v.site.x, v.site.y end
			if dist(ax, ay, px, py) <= 300.0 then return end
		end
	end
	local now = C.time.now
	track_vehicles(px, py, pz, now)
	-- Bystander incidents the native game usually ignores:
	-- 1) a car burning on the street -> fire dept;
	-- 2) an NPC-on-NPC carjacking -> police;
	-- 3) a bad crash with a dead or badly hurt civilian near a car -> police + EMS.
	-- Only script-side dispatch is used; no unverified LAW report native.
	if now - incident_at >= 15.0 then
		for v in near(VEHICLES, px, py, pz, 30.0) do
			local okv, drv = call("VEHICLE::GET_PED_IN_VEHICLE_SEAT", "h,i32->h", v, -1)
			local vx, vy, vz = position(v)
			local in_range = vx ~= nil and vy ~= nil and dist(vx, vy, px, py) <= 30.0
			if in_range then
				local _, onfire = call("VEHICLE::IS_VEHICLE_ON_FIRE", "h->b", v)
				if onfire == true and now - (burning_called[v] or -99.0) >= 45.0 then
					burning_called[v] = now
					incident_at = now
					bystander_called[v] = now
					log("police unit: a passer-by called 911 about a burning car")
					M.send_key("fire")
					return
				end
				local new_drv = if okv and valid(drv) and drv ~= ped then drv :: string else nil
				local old = carjack_driver[v]
				if new_drv ~= nil then
					if old ~= nil and old ~= new_drv and old ~= ped and valid(old) and alive(old)
						and now - (carjack_at[v] or -99.0) >= 60.0 then
						local _, old_cop = call("PED::_IS_PED_A_COP", "h->b", old)
						local _, new_cop = call("PED::_IS_PED_A_COP", "h->b", new_drv)
						local ox, oy = position(old)
						local _, old_fighting = call("PED::IS_PED_IN_COMBAT", "h,h->b", old, new_drv)
						local _, stolen = call("VEHICLE::IS_VEHICLE_STOLEN", "h->b", v)
						if old_cop ~= true and new_cop ~= true and ox ~= nil and oy ~= nil
							and vx ~= nil and vy ~= nil and dist(ox, oy, vx, vy) <= 12.0
							and (old_fighting == true or stolen == true) then
							carjack_at[v] = now
							incident_at = now
							bystander_called[v] = now
							log("police unit: a passer-by called 911 about a carjacking (the driver who took the car is the suspect)")
							local okp, _, _, pu = M.call_police()
							if okp and pu ~= nil then M.mark_suspect(pu.incident, new_drv, "carjacking") end
							return
						end
					end
					carjack_driver[v] = new_drv
				else
					carjack_driver[v] = nil
				end
			end
		end
	end
	-- A dead or badly hurt non-police civilian lying beside a vehicle: call it
	-- a bad crash (cooldown per victim via bystander_called).
	if now - incident_at >= 15.0 then
		for _, p in people_near(px, py, pz, 30.0, ped) do
			if p ~= ped and bystander_called[p] == nil then
				local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
				if cop ~= true then
					local bad = not alive(p)
					if not bad then
						local h, m = health(p)
						if h ~= nil and m ~= nil and m > 0 and h / m < 0.25 then bad = true end
					end
					if bad then
						local x, y = position(p)
						if x ~= nil and y ~= nil and vehicle_near(x, y, pz, 12.0) ~= nil then
							bystander_called[p] = now
							incident_at = now
							if OPT.exempt and player_caused_crash(p, ped, pz) then
								log("police unit: a bad crash caused by the player; bystander report skipped (player crash exempt)")
								return
							end
							local suspect = crash_suspect(p, ped, pz, now)
							log("police unit: a passer-by called 911 about a bad crash" ..
								(if suspect ~= nil then " (the other driver is the suspect)" else ""))
							local okp, _, _, pu = M.call_police()
							M.send_key("ems")
							if suspect ~= nil and okp and pu ~= nil then
								M.mark_suspect(pu.incident, suspect, "crash")
							end
							return
						end
					end
				end
			end
		end
	end
	-- 0-star unarmed brawl: after 2.5 s call our own 911 dispatch and send a
	-- nearby idle game officer to arrest the attacker once.
	if mf ~= nil and mf.called ~= true and mf.baseline == 0 and now - mf.start >= 2.5
		and (wanted_now == 0 or mf.cleared_at ~= nil) then
		local _, armed = call("WEAPON::IS_PED_ARMED", "h,i32->b", ped, 7)
		local _, in_veh = call("PED::IS_PED_IN_ANY_VEHICLE", "h,b,b,b->b", ped, false, true, false)
		if armed ~= true and in_veh ~= true then
			mf.called = true
			log("police unit: a passer-by called 911: someone is beating you up")
			for _, q in people_near(px, py, pz, 40.0, ped) do
				if alive(q) and not mf.enlisted[q] then
					local _, qcop = call("PED::_IS_PED_A_COP", "h->b", q)
					if qcop == true then
						local _, in_fight = call("PED::IS_PED_IN_COMBAT", "h,h->b", q, mf.p)
						if in_fight ~= true then
							mf.enlisted[q] = true
							log("police unit: a nearby idle officer was sent to arrest the attacker")
							call("AUDIO::STOP_PED_SPEAKING", "h,b->", q, true)
							call("TASK::TASK_ARREST_PED", "h,h->", q, mf.p)
						end
					end
				end
			end
			M.call_police()
			return
		end
	end
	for p, at in bystander_seen do
		if not alive(p) or now - at > 8.0 then bystander_seen[p] = nil end
	end
	for p, at in bystander_called do
		if now - at > 60.0 then bystander_called[p] = nil end
	end
	for v, at in carjack_at do
		if now - at > 120.0 or not valid(v) then carjack_at[v] = nil; carjack_driver[v] = nil end
	end
	for v, at in burning_called do
		if now - at > 120.0 or not valid(v) then burning_called[v] = nil end
	end
	for _, p in people_near(px, py, pz, 30.0, ped) do
		if alive(p) and p ~= ped then
			local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
			if cop ~= true and bystander_called[p] == nil then
				local _, armed = call("WEAPON::IS_PED_ARMED", "h,i32->b", p, 7)
				if armed == true then
					local _, w = call("WEAPON::GET_SELECTED_PED_WEAPON", "h->u32", p)
					local heat = weapon_heat_of(w)
					local _, shooting = call("PED::IS_PED_SHOOTING", "h->b", p)
					local danger = heat >= 0.7 or shooting == true
					if not danger then
						local x0, y0 = position(p)
						if x0 ~= nil and y0 ~= nil then
							for _, q in people_near(x0, y0, pz, 15.0, ped) do
								if q ~= p and alive(q) then
									local _, qcop = call("PED::_IS_PED_A_COP", "h->b", q)
									local _, qarmed = call("WEAPON::IS_PED_ARMED", "h,i32->b", q, 7)
									if qcop ~= true and qarmed == true then danger = true; break end
								end
							end
						end
					end
					local x, y = position(p)
					local seen = false
					if x ~= nil and y ~= nil and dist(x, y, px, py) <= 30.0 then
						for _, w in people_near(x, y, pz, 25.0, ped) do
							if alive(w) and w ~= p and w ~= ped then
								local _, wcop = call("PED::_IS_PED_A_COP", "h->b", w)
								local _, warm = call("WEAPON::IS_PED_ARMED", "h,i32->b", w, 7)
								if wcop ~= true and warm ~= true then seen = true; break end
							end
						end
					end
					if seen and danger then
						bystander_seen[p] = bystander_seen[p] or now
						if now - (bystander_seen[p] or now) >= 4.0 then
							bystander_called[p] = now
							log("police unit: a passer-by called 911 about an armed suspect on the street")
							M.call_police()
							return
						end
					end
				end
			end
		end
	end
end

local function lead_alive(u: Unit): boolean
	for _, o in u.crew do
		if o ~= nil and alive(o :: string) then return true end
	end
	return false
end

local function merge_scene(a: any, b: any)
	if a == nil or b == nil then return end
	b.heat = math.max(b.heat or 0.0, a.heat or 0.0)
	b.heat_at = a.heat_at or b.heat_at
	b.pressed_s = math.max(b.pressed_s or 0.0, a.pressed_s or 0.0)
	b.backups = math.max(b.backups or 0, a.backups or 0)
	b.backup_at = a.backup_at or b.backup_at
	b.swat_at = a.swat_at or b.swat_at
	b.heavy_waves = math.max(b.heavy_waves or 0, a.heavy_waves or 0)
	b.heavy_at = a.heavy_at or b.heavy_at
	b.noose_at = a.noose_at or b.noose_at
	b.tank_at = a.tank_at or b.tank_at
	b.air_at = a.air_at or b.air_at
	b.acted = b.acted or a.acted
	b.quiet_since = math.min(b.quiet_since or C.time.now, a.quiet_since or C.time.now)
	b.ems_at = a.ems_at or b.ems_at
	b.fire_at = a.fire_at or b.fire_at
	for p, at in a.threats do b.threats[p] = at end
	for p, h in a.threat_heat do b.threat_heat[p] = h end
	b.search_from = math.min(b.search_from or C.time.now, a.search_from or C.time.now)
	for _, anc in a.anchors do table.insert(b.anchors, anc) end
	b.had_threat = b.had_threat or a.had_threat
end

-- If every officer of a scene's lead unit is down, the next police unit of
-- that same scene (regular backup first, then SWAT/NOOSE) takes over heat,
-- escalation and support calls. Each incident is handled on its own, so one
-- area's lead can never take over another area's response.
function P.lead_tick()
	for _, inc in C.incidents do
		local old: Unit? = nil
		local lost: boolean = false
		local lead = inc.lead
		if lead ~= nil then
			if lead.phase == "leave" then
				-- The scene ended normally and the lead is driving off.
				lead.lead = false
				inc.lead, inc.orphan = nil, nil
			elseif lead_alive(lead) then
				inc.orphan = nil -- a living lead is running the scene again
			elseif lead.phase == "load" or lead.phase == "car" or lead.phase == "crew" then
				-- The crew is still being made or seated: the unit is not down.
			else
				-- A finished scene ended normally; only an unfinished one is a loss.
				if lead.scene ~= nil and not lead.scene.ended then old = lead end
				-- The lead never reached a scene (drive failed, models failed), or
				-- failed while driving in with an inherited scene (the finish
				-- ended it): the other units of this scene are still on their way
				-- or there.
				if lead.scene == nil or lead.scene.ended then lost = true end
				lead.lead = false
				if lead.role == nil then lead.role = "spent" end
				inc.lead = nil
				if old ~= nil then
					if inc.orphan == nil then
						inc.orphan = old.scene
					else
						merge_scene(inc.orphan, old.scene)
						inc.orphan = old.scene
					end
					log("police unit: the lead unit is down, waiting for another unit to take over")
				end
			end
		end
		if inc.orphan ~= nil then
			local pick, pick_score = nil, 99
			for _, u in C.units_in(inc, "police") do
				-- A crew already on scene takes over first; a unit still driving
				-- in (or redeploying to this scene) with live people in the car
				-- can take over too, so a wiped lead does not leave the scene
				-- without a lead until the next wave dismounts.
				if u ~= old and u.role ~= "tank" and u.role ~= "air" and lead_alive(u)
					and (u.phase == "out" or u.phase == "drive" or u.phase == "redeploy") then
					local score = 3
					if u.role == "backup" or u.role == "earlier" then score = 1
					elseif u.role == "swat" or u.role == "noose" then score = 2 end
					if u.phase ~= "out" then score += 10 end
					if score < pick_score then pick, pick_score = u, score end
				end
			end
			if pick ~= nil then
				if pick.scene ~= nil then
					merge_scene(inc.orphan, pick.scene)
				else
					-- Still on the way: it inherits the dead lead's scene now and
					-- keeps running it when it gets out (the arrival scene_start
					-- leaves an existing scene alone).
					pick.scene = inc.orphan
				end
				inc.orphan = nil
				pick.lead = true
				inc.lead = pick
				log(string.format("police unit: %s takes over the response", pick.who or "backup"))
			end
		elseif inc.lead == nil and lost then
			-- The called lead failed before reaching the scene: promote the
			-- nearest live unit of this same scene (a backup or an earlier unit
			-- that is still driving in), so the scene keeps a lead for heat,
			-- escalation and support calls.
			local pick, pick_score = nil, 99
			for _, u in C.units_in(inc, "police") do
				if u ~= lead and u.phase ~= "gone" and u.phase ~= "leave" and u.role ~= "tank" and u.role ~= "air"
					and ((u.phase == "load" or u.phase == "car" or u.phase == "crew") or lead_alive(u)) then
					local score = 3
					if u.role == "backup" or u.role == "earlier" then score = 1
					elseif u.role == "swat" or u.role == "noose" then score = 2 end
					if score < pick_score then pick, pick_score = u, score end
				end
			end
			if pick ~= nil then
				pick.lead = true
				inc.lead = pick
				log(string.format("police unit: %s takes over the response", pick.who or "backup"))
			end
		end
	end
end

P.police_ready = police_ready
P.search_poll = search_poll
P.tank_poll = tank_poll
P.heli_task = heli_task
P.air_poll = air_poll
return P
