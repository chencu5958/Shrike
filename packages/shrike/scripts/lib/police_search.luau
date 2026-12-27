local S = {}
-- Searching: the walk to a spot, the foot search, the car chase and the arrest
-- of a named suspect. Split out of police.luau (DESIGN.md, section 9).
local C = require("@/core")
local M = require("@/dispatch")
local Doors = require("@/doors")
local Ctx = require("@/police_ctx")
local Sup = require("@/police_support")
local call = C.call
local log = C.log
local valid = C.valid
local alive = C.alive
local me = C.me
local position = C.position
local dist = C.dist
local near = C.near
local people_near = C.people_near
local road = C.road
local health = C.health
local OPT = C.OPT
local EMPTY_HANDLE = C.EMPTY_HANDLE
local SEARCH_M = C.SEARCH_M
local SEARCH_S = C.SEARCH_S
local SEARCH_TASK_S = C.SEARCH_TASK_S
local off_of = Ctx.off_of
local inside_point = Ctx.inside_point
local inside_entity = Ctx.inside_entity
local nearby_interiors = Ctx.nearby_interiors
local is_lead = Ctx.is_lead
local leads_of = Ctx.leads_of
local push_lead = Ctx.push_lead
local air_poll = Sup.air_poll
C.need("police_search", Ctx, "off_of", "inside_entity", "inside_point", "is_lead", "leads_of", "nearby_interiors", "push_lead")
C.need("police_search", Sup, "air_poll")
C.need("police_search", M, "boat_drive", "drive_to", "in_water")
C.need("police_search", Doors, "request")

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
-- A perimeter post for an officer who cannot (or should not) go in: a spot on
-- a ring around the building, facing it, held while the target stays inside.
-- The angle is fixed per crew slot, so the posts do not shuffle about; the walk
-- is re-issued only every 6 s, and once he is there he is simply turned at the
-- building (no wandering, no fighting the walk task every poll).
local function contain_post(u: Unit, o: string, contain: any): boolean
	local sc = u.scene
	local now = C.time.now
	local rec = off_of(sc, o)
	local idx, n = 1, 0
	for i, p in u.crew do
		if alive(p) then n += 1 end
		if p == o then idx = i end
	end
	n = math.max(n, 1)
	local ang = (idx - 1) * (math.pi * 2 / n) + 0.4
	local px2 = contain.x + math.cos(ang) * 24.0
	local py2 = contain.y + math.sin(ang) * 24.0
	local s = rec.post
	local ox, oy = position(o)
	local there = ox ~= nil and oy ~= nil and dist(ox, oy, px2, py2) <= 6.0
	-- Walk only when he is not on the post yet (and not more than once every 6 s,
	-- so a walk that is under way is not restarted every poll); once there, just
	-- keep him turned at the building.
	if s == nil or (not there and now - s.at >= 6.0) then
		rec.post = { x = px2, y = py2, at = now }
		rec.spot = nil
		call("TASK::TASK_GO_TO_COORD_ANY_MEANS", "h,v3,f32,h,b,u32,f32->", o, px2, py2, contain.z, 2.4, EMPTY_HANDLE, false, 0, -1.0)
	elseif there then
		call("TASK::TASK_TURN_PED_TO_FACE_COORD", "h,v3,i32->", o, contain.x, contain.y, contain.z, 2000)
	end
	return true
end

-- Every officer of this unit that is still outside the building holds a post.
local function contain_poll(u: Unit, contain: any)
	for _, o in u.crew do
		if alive(o) and not inside_entity(o) then contain_post(u, o :: string, contain) end
	end
end

local function search_poll(u: Unit, px: number, py: number, pz: number, only: { [string]: boolean }?)
	local sc = u.scene
	local now = C.time.now
	sc.off = sc.off or {}
	-- A dead officer's record goes with him: the spot, the task and the
	-- timers in it are all stale (DESIGN.md, section 9 step 3).
	for k in pairs(sc.off) do
		if not alive(k) then sc.off[k] = nil end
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
			local s = off_of(sc, o).spot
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
					off_of(sc, o).spot = { x = tx or ax, y = ty or ay, at = now }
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
						off_of(sc, o).spot = { x = bx, y = by, at = now }
						call("TASK::TASK_GO_TO_COORD_ANY_MEANS", "h,v3,f32,h,b,u32,f32->", o, bx, by, bz, 1.8, EMPTY_HANDLE, false, 0, -1.0)
					else
						local tx, ty = bx, by
						for try = 0, 3 do
							local ang = (gidx - 1) * (math.pi * 2 / n) + spin + try * 1.2 + math.random() * 0.4
							-- Room to room: the step grows with each pick (2-6 m, then
							-- 8-14 m, then 14-18 m) so the officer walks the building
							-- instead of circling within four metres of the doorway,
							-- which is where every interior search used to end.
							local step = (math.floor(now / SEARCH_TASK_S) + gidx) % 3
							local r = 2.0 + step * 6.0 + math.random() * 4.0
							local cx, cy = bx + math.cos(ang) * r, by + math.sin(ang) * r
							tx, ty = cx, cy
							if not officer_inside or inside_point(cx, cy, bz) then break end
						end
						off_of(sc, o).spot = { x = tx, y = ty, at = now }
						call("TASK::TASK_GO_TO_COORD_ANY_MEANS", "h,v3,f32,h,b,u32,f32->", o, tx, ty, bz, 1.4, EMPTY_HANDLE, false, 0, -1.0)
					end
				else
					-- Outside: the search route is the building's own doors (see
					-- below); with no door-table hits nearby, every other officer
					-- checks the probed interiors and the rest fan out on the street.
					local door = nil
					-- The game's own door table (already cached by the door module) knows
					-- every door of the building, corridors included; the interior probe
					-- only ever held one point per building, so a corridor with eight doors
					-- got one visit and the rest were never looked at. The doors are walked
					-- as the search route now; the interior points stay as the fallback.
					if sc.door_spots_at == nil or now - sc.door_spots_at >= 12.0 then
						sc.door_spots = Doors.near(ax, ay, az, 45.0, 16)
						sc.door_spots_at = now
					end
					local pool: { any } = {}
					for _, d in (sc.door_spots or {}) do table.insert(pool, d) end
					if #pool == 0 and i % 2 == 1 then
						for _, d in nearby_interiors(ax, ay, az) do table.insert(pool, d) end
					end
					if #pool > 0 then
						local start = (math.floor((gidx - 1) / 2) + math.floor(now / 10.0)) % #pool + 1
						for k = 0, #pool - 1 do
							local d = pool[(start - 1 + k) % #pool + 1]
							local bad = sc.bad_doors ~= nil and sc.bad_doors[d.id] ~= nil and now - sc.bad_doors[d.id] < 120.0
							local taken = false
							for other, rec in pairs(sc.off) do
								local os = rec.spot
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
						off_of(sc, o).spot = { x = door.x, y = door.y, at = now, door = door.id, fx = ox, fy = oy }
						call("TASK::TASK_GO_TO_COORD_ANY_MEANS", "h,v3,f32,h,b,u32,f32->", o, door.x, door.y, door.z, 2.0, EMPTY_HANDLE, false, 0, -1.0)
					else
						local chosen_x, chosen_y = nil, nil
						for try = 0, 3 do
							local ang = (gidx - 1) * (math.pi * 2 / n) + spin + try * 1.1 + math.random() * 0.4
							local r = 6.0 + math.random() * (SEARCH_M - 6.0)
							local tx, ty = ax + math.cos(ang) * r, ay + math.sin(ang) * r
							local taken = false
							for other, rec in pairs(sc.off) do
								local os = rec.spot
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
						off_of(sc, o).spot = { x = chosen_x :: number, y = chosen_y :: number, at = now }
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

S.walk_direct = walk_direct
S.search_poll = search_poll
S.contain_poll = contain_poll
S.contain_post = contain_post
S.pursuit_poll = pursuit_poll
S.wanted_poll = wanted_poll
return S
