local P = {}
-- Shrike police: threat handling, active searching, passing police, backup/heat escalation, tank and air support.
local C = require("@/core")
local M = require("@/dispatch")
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
local WEAPON_HEAT = C.WEAPON_HEAT
local units = C.units
local COUNT = C.COUNT
local time = C.time
local ped_type = C.ped_type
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
	call("PED::SET_PED_COMBAT_ABILITY", "h,i32->", o, 2)
	call("PED::SET_PED_ACCURACY", "h,i32->", o, 65)
	call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", o, false)
end

-- Shared last-known spots across every police unit: an officer down, a suspect
-- last seen, or someone shooting at officers. All units read this list.
type Lead = { x: number, y: number, z: number, at: number, kind: string, ped: string? }
local shared_leads: { Lead } = {}
local function push_lead(x: number, y: number, z: number, kind: string, who: string?)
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

-- With no one to fight: officers walk between spots around you, or around
-- where the threats were last seen, looking for them.
local function search_poll(u: Unit, px: number, py: number, pz: number)
	local sc = u.scene
	for _, o in u.crew do
		if alive(o) then
			local ox, oy = position(o :: string)
			if ox ~= nil and oy ~= nil then
				local s = sc.spot[o]
				if s == nil or C.time.now - s.at >= SEARCH_TASK_S or dist(ox, oy, s.x, s.y) <= 2.5 then
					local ax, ay, az = px, py, pz
					local best, best_d, best_lead = nil, math.huge, nil
					for _, a in sc.anchors do
						local d = dist(ox, oy, a[1], a[2])
						if d < best_d then best, best_d = a, d end
					end
					-- Leads from other units (officer down, suspect last seen) win if nearer.
					for _, l in shared_leads do
						if C.time.now - l.at <= 120.0 and dist(l.x, l.y, px, py) <= 140.0 then
							local d = dist(ox, oy, l.x, l.y)
							if d < best_d then best, best_d, best_lead = { l.x, l.y, l.z }, d, l end
						end
					end
					if best ~= nil then ax, ay, az = best[1], best[2], best[3] end
					-- If the lead still has an entity (corpse, suspect), walk to it so
					-- the game's navigation can take the right doors and stairs.
					local target = best_lead and best_lead.ped
					if target ~= nil and valid(target) then
						sc.spot[o] = { x = ax, y = ay, at = C.time.now }
						call("TASK::TASK_GO_TO_ENTITY", "h,h,i32,f32,f32->", o, target, 15000, 2.0, 2.0)
					else
						local ang = math.random() * math.pi * 2
						local r = 4.0 + math.random() * SEARCH_M
						local tx, ty = ax + math.cos(ang) * r, ay + math.sin(ang) * r
						sc.spot[o] = { x = tx, y = ty, at = C.time.now }
						call("TASK::TASK_GO_TO_COORD_ANY_MEANS", "h,v3,f32,h,b,u32,f32->", o, tx, ty, az, 2.0, EMPTY_HANDLE, false, 0, -1.0)
					end
				end
			end
		end
	end
end

-- Peds fighting the player or any officer, or shooting, remembered for a few seconds.
local function hot_near(u: Unit, ped: string, px: number, py: number, pz: number, radius: number): { [string]: number }
	u.hot = u.hot or {}
	local now = C.time.now
	for p, at in u.hot do
		if now - at > 6.0 or not alive(p) then u.hot[p] = nil end
	end
	local officers: { string } = {}
	for _, v in units do
		if v.svc.key == "police" and v.phase == "out" then
			for _, o in v.crew do
				if alive(o) then officers[#officers + 1] = o :: string end
			end
		end
	end
	for _, p in people_near(px, py, pz, radius, ped) do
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
					for _, o in officers do
						local _, on_them = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, o)
						if on_them == true then hot = true; break end
					end
				end
				if hot then u.hot[p] = now end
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
	local best, best_d = nil, math.huge
	for p in hot_near(u, ped, px, py, pz, 95.0) do
		local x, y = position(p)
		if x ~= nil and y ~= nil then
			local d = dist(x, y, px, py)
			if d < best_d then best, best_d = p, d end
		end
	end
	if best ~= nil then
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
local function heli_task(u: Unit, px: number, py: number, pz: number, speed: number)
	local pilot, car = u.crew[1], u.car
	if valid(pilot) and valid(car) then
		-- Mission 4 follows a target entity: give it the player, or it just hovers.
		local target = me() or EMPTY_HANDLE
		call("TASK::TASK_HELI_MISSION", "h,h,h,h,v3,i32,f32,f32,f32,i32,f32,i32,v3,v3->",
			pilot, car, EMPTY_HANDLE, target, px, py, pz, 4, speed, 20.0, -1.0, 80.0, 40.0, 10,
			0.0, 0.0, 0.0, 0.0, 0.0, 0.0)
	end
end

-- The helicopter: it hovers over you and its gunners fire at the attackers.
local function air_poll(u: Unit, ped: string, px: number, py: number, pz: number): boolean
	local sc, car = u.scene, u.car
	if not valid(car) or not alive(u.crew[1]) then return false end
	if u.polls % 8 == 0 then
		call("VEHICLE::SET_HELI_BLADES_FULL_SPEED", "h->", car :: string)
		heli_task(u, px, py, pz + 28.0, 20.0)
	end
	local best, best_d = nil, math.huge
	for p in hot_near(u, ped, px, py, pz, 95.0) do
		local x, y = position(p)
		if x ~= nil and y ~= nil then
			local d = dist(x, y, px, py)
			if d < best_d then best, best_d = p, d end
		end
	end
	if best ~= nil then
		sc.acted, sc.quiet_since = true, C.time.now
		u.doing = "air support firing"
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
	u.doing = if sc.acted then "searching from the air" else "overhead"
	return C.time.now - sc.quiet_since < SEARCH_S
end

-- One shared look around the player and every officer on scene: a fight that
-- starts near one unit is seen by all of them (and by the dispatch heat).
local shared_hot: { [string]: number } = {}
local shared_suspects: { [string]: number } = {}
local last_scan = -99.0
local function scan_shared_threats(ped: string, px: number, py: number, pz: number)
	local now = C.time.now
	if now - last_scan < 1.1 then return end
	last_scan = now
	for p, at in shared_hot do
		if not alive(p) or now - at > THREAT_COOL_S then shared_hot[p] = nil end
	end
	for p, at in shared_suspects do
		if not alive(p) or now - at > 8.0 then shared_suspects[p] = nil end
	end
	for i = #shared_leads, 1, -1 do
		if now - shared_leads[i].at > 120.0 then table.remove(shared_leads, i) end
	end
	local cops: { string } = {}
	for _, v in units do
		if v.svc.key == "police" and v.phase == "out" then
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
					local heat = if type(w) == "number" then (WEAPON_HEAT[w] or 0.8) else 0.8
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

local function police_poll(u: Unit, ped: string, px: number, py: number, pz: number): boolean
	local sc = u.scene
	-- Ready from the start, so they react to being shot at at once (the tank's
	-- driver stays as he is, in the tank).
	for _, o in u.crew do
		if alive(o) and u.role ~= "tank" then police_ready(sc, o :: string) end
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
					push_lead(lp[1], lp[2], lp[3], "officer down", key)
					log(string.format("%s unit: an officer is down, last spot shared (%.0f m from you)", u.svc.key, dist(lp[1], lp[2], px, py)))
				end
			end
		end
	end
	if u.role == "tank" then return tank_poll(u, ped, px, py, pz) end
	if u.role == "air" then return air_poll(u, ped, px, py, pz) end
	scan_shared_threats(ped, px, py, pz)
	for p, at in shared_hot do
		if sc.threats[p] == nil and u.role == nil
			and C.time.now - (sc.threat_log_at or -99) >= 2.5 then
			sc.threat_log_at = C.time.now
			local _, on_you = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, ped)
			log("police unit: a threat (" .. (if on_you == true then "attacking you" else "shooting or fighting") .. ")")
		end
		sc.threats[p] = at
		local _, w = call("WEAPON::GET_SELECTED_PED_WEAPON", "h->u32", p)
		if type(w) == "number" then sc.threat_heat[p] = WEAPON_HEAT[w] or 0.8 end
	end
	-- A threat is kept while alive and near you or any officer of any unit.
	local function near_unit(x: number, y: number): boolean
		if dist(x, y, px, py) <= THREAT_FAR_M then return true end
		for _, v in units do
			if v.svc.key == "police" and v.phase == "out" then
				for _, o in v.crew do
					if alive(o) then
						local ox, oy = position(o :: string)
						if ox ~= nil and oy ~= nil and dist(ox, oy, x, y) <= THREAT_FAR_M then return true end
					end
				end
			end
		end
		return false
	end
	local list: { string } = {}
	for p, at in sc.threats do
		local x, y, z = position(p)
		local gone = not alive(p)
		if gone or x == nil or y == nil or not near_unit(x, y) or C.time.now - at > THREAT_COOL_S then
			sc.threats[p] = nil
			if sc.drawn[p] ~= nil then
				sc.drawn[p] = nil
				if valid(p) then call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", p, false) end
			end
			if not gone and x ~= nil and y ~= nil then
				table.insert(sc.anchors, { x, y, z or pz })
				if #sc.anchors > 8 then table.remove(sc.anchors, 1) end
				push_lead(x, y, z or pz, "suspect last seen", p)
			end
			if u.role == nil then log(if gone then "police unit: a threat dealt with" else "police unit: a threat lost") end
		else
			table.insert(list, p)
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
			if u.role == nil then log("police unit: searching for the ones that got away") end
		end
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
		if #suspects > 0 then
			if u.role == nil and (sc.suspect_at == nil or C.time.now - sc.suspect_at >= 10.0) then
				sc.suspect_at = C.time.now
				log(string.format("police unit: %d armed suspect(s) near the caller, moving in", #suspects))
			end
			for _, o in u.crew do
				if alive(o) then
					local ox, oy = position(o :: string)
					local best, best_d = nil, math.huge
					for _, p in suspects do
						local x, y = position(p)
						if ox ~= nil and oy ~= nil and x ~= nil and y ~= nil then
							local d = dist(ox, oy, x, y)
							if d < best_d then best, best_d = p, d end
						end
					end
					if best ~= nil then
						local w = sc.warn_at[best]
						if w == nil then
							sc.warn_at[best] = C.time.now
							w = C.time.now
							-- Give the suspect a chance to put hands up; firing flips them to combat.
							call("TASK::TASK_HANDS_UP", "h,i32,h,i32,i32->", best, 12000, o :: string, -1, 0)
							if u.role == nil then
								log("police unit: warning an armed suspect to put the weapon down")
							end
						end
						local every = if C.time.now - w < 8.0 then 3.0 else 5.0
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
	-- The game's own police passing by join the fight (not part of this unit).
	if u.polls % 4 == 0 then
		for p in people_near(px, py, pz, JOIN_M, ped) do
			if alive(p) and (sc.joined[p] == nil or C.time.now - sc.joined[p] >= JOIN_AGAIN_S) then
				local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
				if cop == true then
					local x, y = position(p)
					local best, best_d = nil, math.huge
					for _, t in list do
						local tx, ty = position(t)
						if x ~= nil and y ~= nil and tx ~= nil and ty ~= nil then
							local d = dist(x, y, tx, ty)
							if d < best_d then best, best_d = t, d end
						end
					end
					if best ~= nil then
						if sc.joined[p] == nil then log("police unit: a passing cop joined the fight") end
						sc.joined[p] = C.time.now
						call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", p, false)
						call("AUDIO::STOP_PED_SPEAKING", "h,b->", p, true)
						call("TASK::TASK_COMBAT_PED", "h,h,u32,i32,i32,i32->", p, best, 0, 0, 0, 0)
					end
				end
			end
		end
	end
	-- The attackers turn on the officers near them (they kept on at you).
	for _, p in list do
		local _, on_you = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, ped)
		if on_you == true and C.time.now - (sc.drawn[p] or -99) >= DRAW_AGAIN_S then
			local x, y = position(p)
			local best, best_d = nil, DRAW_M
			for _, v in units do
				if v.svc.key == "police" and v.phase == "out" then
					for _, o in v.crew do
						local ox, oy = position(o or "")
						if alive(o) and ox ~= nil and oy ~= nil and x ~= nil and y ~= nil and dist(ox, oy, x, y) < best_d then
							best, best_d = o, dist(ox, oy, x, y)
						end
					end
				end
			end
			if best ~= nil then
					if x ~= nil and y ~= nil then push_lead(x, y, pz, "suspect firing at officers", p) end
				if sc.drawn[p] == nil and u.role == nil
					and C.time.now - (sc.turned_log_at or -99) >= 3.0 then
					sc.turned_log_at = C.time.now
					log("police unit: an attacker turned on the officers")
				end
				sc.drawn[p] = C.time.now
				-- Their own reactions off, so they keep to the officer rather than going back to you.
				call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", p, true)
				call("TASK::TASK_COMBAT_PED", "h,h,u32,i32,i32,i32->", p, best, 0, 0, 0, 0)
			end
		end
	end
	-- Dispatch heat: what the fight weighs right now, and the tiers it calls.
	if u.role == nil then
		local dt = math.clamp(C.time.now - (sc.heat_at or C.time.now), 0.0, 2.0)
		sc.heat_at = C.time.now
		local down, hurt, cops = 0, 0, 0
		for _, v in units do
			if v.svc.key == "police" and v.phase ~= "gone" then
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
		local gain = 1.0 + 0.6 * #list + arms + (if hit_now then 0.3 * hurt else 0.0) + 2.0 * down
			+ (if #list > math.max(cops - down, 1) then 1.5 else 0.0)
			+ (if crowd >= 3 then 0.5 else 0.0)
			+ (if (sc.pressed_s or 0.0) >= 5.0 then 0.5 else 0.0)
		sc.heat = math.min(HEAT_ALL, (sc.heat or 0.0) + gain * dt)
		local heat = sc.heat :: number
		if heat >= HEAT_BACKUP and (sc.backup_at == nil
			or (C.time.now - sc.backup_at >= BACKUP_EVERY_S and sc.backups < BACKUPS_MAX)) then
			sc.backups += 1
			sc.backup_at = C.time.now
			log(string.format("police unit: heat %.0f (%d shooters, %.1f arms, %d hurt, %d down): backup %d requested",
				heat, #list, arms, hurt, down, sc.backups))
			M.send_extra("backup")
		elseif sc.backup_at ~= nil and sc.swat_at == nil and heat >= HEAT_SWAT then
			sc.swat_at = C.time.now
			log(string.format("police unit: heat %.0f (%d shooters, %.1f arms, %d down): SWAT requested", heat, #list, arms, down))
			M.send_extra("swat")
		elseif sc.swat_at ~= nil and sc.noose_at == nil and heat >= HEAT_NOOSE then
			sc.noose_at = C.time.now
			log(string.format("police unit: heat %.0f (%d shooters, %.1f arms, %d down): NOOSE heavy unit requested", heat, #list, arms, down))
			M.send_extra("noose")
		elseif sc.noose_at ~= nil and sc.air_at == nil and heat >= HEAT_ALL
			and (#list >= 3 or arms >= 3.5 or down >= 2) then
			sc.air_at, sc.tank_at = C.time.now, C.time.now
			log(string.format("police unit: heat %.0f (%d shooters, %.1f arms, %d down): tank and air support requested", heat, #list, arms, down))
			M.send_extra("tank")
			M.send_extra("air")
		end
		if sc.swat_at ~= nil and C.time.now - sc.swat_at < 6 then
			u.doing = "SWAT called"
		elseif sc.backup_at ~= nil and C.time.now - sc.backup_at < 6 then
			u.doing = "backup called"
		end
	end
	for i, o in u.crew do
		if alive(o) then
			local ox, oy = position(o :: string)
			local best, best_d = nil, math.huge
			local cands: { { p: string, d: number } } = {}
			for _, p in list do
				local x, y = position(p)
				if ox ~= nil and oy ~= nil and x ~= nil and y ~= nil then
					local d = dist(ox, oy, x, y)
					table.insert(cands, { p = p, d = d })
					if d < best_d then best, best_d = p, d end
				end
			end
			-- Spread officers across different threats instead of all piling on one.
			if #cands > 1 then
				table.sort(cands, function(a: any, b: any): boolean return a.d < b.d end)
				best = cands[((i - 1) % #cands) + 1].p
			end
			if best ~= nil then
				local _, shooting = call("PED::IS_PED_SHOOTING", "h->b", o)
				if shooting == true then sc.shot_at[o] = C.time.now end
				local _, fighting = call("PED::IS_PED_IN_COMBAT", "h,h->b", o, best)
				local since = C.time.now - (sc.tasked[o] or -99)
				-- Again when: not fighting the nearest, stood without firing (froze), or now and then.
				local stalled = since >= STALL_S and C.time.now - (sc.shot_at[o] or -99) >= STALL_S
				if (fighting ~= true and since >= ENGAGE_AGAIN_S) or stalled or since >= RETARGET_S then
					sc.tasked[o] = C.time.now
					call("AUDIO::STOP_PED_SPEAKING", "h,b->", o, true)
					call("TASK::TASK_COMBAT_PED", "h,h,u32,i32,i32,i32->", o, best, 0, 0, 0, 0)
				end
			end
		end
	end
	return true
end

P.police_poll = police_poll
local bystander_seen: { [string]: number } = {}
local bystander_called: { [string]: number } = {}

-- A passer-by near an armed stranger on the street calls 911 after a moment.
function P.bystander_tick(ped: string, px: number, py: number, pz: number)
	for _, v in units do
		if v.svc.key == "police" and v.phase ~= "gone" then return end
	end
	local now = C.time.now
	for p, at in bystander_seen do
		if not alive(p) or now - at > 8.0 then bystander_seen[p] = nil end
	end
	for p, at in bystander_called do
		if now - at > 60.0 then bystander_called[p] = nil end
	end
	for _, p in people_near(px, py, pz, 30.0, ped) do
		if alive(p) and p ~= ped then
			local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
			if cop ~= true and bystander_called[p] == nil then
				local _, armed = call("WEAPON::IS_PED_ARMED", "h,i32->b", p, 7)
				if armed == true then
					local _, w = call("WEAPON::GET_SELECTED_PED_WEAPON", "h->u32", p)
					local heat = if type(w) == "number" then (WEAPON_HEAT[w] or 0.8) else 0.8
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

P.police_ready = police_ready
P.search_poll = search_poll
P.tank_poll = tank_poll
P.heli_task = heli_task
P.air_poll = air_poll
return P
