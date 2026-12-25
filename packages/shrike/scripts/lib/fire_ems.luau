local F = {}
-- Shrike fire and EMS: fire finding/putting out, water cannon, hose crews, kneeling medics and patient care.
local C = require("@/core")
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

-- The medics' kneel: viDuty's first-aid clip (the pick-up-a-bag kneel, seen
-- live 2026-12-16 as viDuty's spikes kneel), played facing the patient and
-- given again each time it ends. PLAY_ENTITY_SCRIPTED_ANIM's params as
-- viDuty's clips.luau lays them out.
local KNEEL = {
	dict = vise.joaat("gameplay@interaction_prop@pickup@med_duffle@default@stand@rh@ground"),
	clip = vise.joaat("base"),
	once = 0x8010, -- clip flags: playing, removed when it ends
	known = nil :: boolean?,
}

local function kneel_ready(): boolean
	if KNEEL.known == false then return false end
	if KNEEL.known == nil then
		local ok, yes = call("STREAMING::DOES_ANIM_DICT_EXIST", "u32->b", KNEEL.dict)
		KNEEL.known = ok and yes == true
		if not KNEEL.known then
			log("the medics' kneel clip isn't in the game: they treat standing")
			return false
		end
	end
	local ok, loaded = call("STREAMING::HAS_ANIM_DICT_LOADED", "u32->b", KNEEL.dict)
	if ok and loaded == true then return true end
	call("STREAMING::REQUEST_ANIM_DICT", "u32->", KNEEL.dict)
	return false
end

-- p kneels where they are, facing (tx, ty). True while they kneel.
local function kneel(p: string, tx: number, ty: number): boolean
	if not kneel_ready() then return false end
	local ok_on, on = call("ENTITY::IS_ENTITY_PLAYING_ANIM", "h,u32,u32,i32->b", p, KNEEL.dict, KNEEL.clip, 1)
	if ok_on and on == true then return true end
	local x, y, z = position(p)
	if x == nil or y == nil or z == nil then return false end
	local b = buffer.create(0x90)
	buffer.writeu32(b, 0x08, KNEEL.dict)
	buffer.writeu32(b, 0x0C, KNEEL.clip)
	buffer.writef32(b, 0x14, 1.0)
	buffer.writef32(b, 0x18, 1.0)
	buffer.writef32(b, 0x20, 0.25) -- blend in, seconds
	buffer.writef32(b, 0x24, 0.25) -- blend out
	buffer.writei32(b, 0x28, -1) -- the whole clip
	buffer.writef32(b, 0x50, -1.0)
	buffer.writeu32(b, 0x40, KNEEL.once)
	buffer.writef32(b, 0x58, x)
	buffer.writef32(b, 0x5C, y)
	buffer.writef32(b, 0x60, z)
	local dx, dy = tx - x, ty - y
	buffer.writef32(b, 0x70, if dx * dx + dy * dy > 0.01 then math.deg(math.atan2(-dx, dy)) % 360 else 0)
	return (call("TASK::PLAY_ENTITY_SCRIPTED_ANIM", "h,buf->", p, b))
end

local function stand_up(p: string?)
	if valid(p) then call("TASK::STOP_ANIM_TASK", "h,u32,u32,f32->", p, KNEEL.dict, KNEEL.clip, 8.0) end
end

-- Fire: what burns near you. People and cars on fire (IS_ENTITY_ON_FIRE),
-- and fires on the ground, found by counting the fires in smaller and smaller
-- circles (seven half-size circles cover a circle) around where you called
-- from and around you, down to one HOSE.spot_m across.
local HOSE = {
	scenario = 0x15354050, -- stand_hose_driveway (the game's hose)
	near_m = 6.0, -- they hose a fire from this close
	spot_m = 5.0, -- a ground fire's circle
	step_s = 3.0, -- a fire gets this long of water a step
	steps = 3, -- steps to put one out (2, 4, then 6 m around it)
	walk_s = 15.0, -- not there by then: they hose it from where they are
	cannon_m = 40.0, -- the truck's water cannon reaches a fire this far from the truck
	cannon_again_s = 4.0, -- the cannon's aim is given again this often
	give_up_s = 100.0, -- still burning after this: the rest goes out at once
}

type Blaze = { x: number, y: number, z: number, e: string? }

-- A fire within r of (x, y), the one nearest (fx, fy) at each step.
local function find_fire(x: number, y: number, z: number, r: number, fx: number, fy: number): (number?, number?)
	while r > HOSE.spot_m do
		local half = r / 2
		local bx, by, best_d = nil, nil, math.huge
		for k = 0, 6 do
			local sx, sy = x, y
			if k > 0 then
				local a = k * math.pi / 3
				sx, sy = x + math.cos(a) * r * 0.866, y + math.sin(a) * r * 0.866
			end
			if fires_at(sx, sy, z, half + 0.05) > 0 then
				local d = dist(sx, sy, fx, fy)
				if d < best_d then bx, by, best_d = sx, sy, d end
			end
		end
		if bx == nil or by == nil then return nil, nil end
		x, y, r = bx, by, half
	end
	return x, y
end

local function burning(u: Unit, ped: string, px: number, py: number, pz: number): { Blaze }
	local out: { Blaze } = {}
	local site = u.scene.site
	local seen: { [string]: boolean } = {}
	local kinds = { VEHICLES }
	if C.ped_type ~= nil then table.insert(kinds, C.ped_type :: number) end
	for _, c in { { site.x, site.y, site.z }, { px, py, pz } } do
		for _, kind in kinds do
			for e in near(kind, c[1], c[2], c[3], FIRE_M) do
				if not seen[e] and not crew_of_any(e) then
					seen[e] = true
					local _, on = call("FIRE::IS_ENTITY_ON_FIRE", "h->b", e)
					local x, y, z = position(e)
					if on == true and x ~= nil and y ~= nil and z ~= nil then
						table.insert(out, { x = x, y = y, z = z, e = e })
					end
				end
			end
		end
		if fires_at(c[1], c[2], c[3], FIRE_M) > 0 then
			local fx, fy = position(u.crew[1] or ped)
			local x, y = find_fire(c[1], c[2], c[3], FIRE_M, fx or c[1], fy or c[2])
			if x ~= nil and y ~= nil then table.insert(out, { x = x, y = y, z = c[3] }) end
		end
	end
	return out
end

-- The water cannon: the driver, still in the fire engine, fires its weapon at
-- the fire (TASK::TASK_VEHICLE_SHOOT_AT_COORD, the game's own task for a
-- vehicle's weapon). The first time, the driver's vehicle weapon is read and
-- logged; none, out of reach, or out of the truck: he gets out and hoses on foot.
local function cannon_off(u: Unit, why: string)
	local sc = u.scene
	local g = sc.gunner
	sc.gunner, sc.cannon_on = nil, false
	if valid(g) then
		call("TASK::CLEAR_PED_TASKS", "h,b->", g, false)
		call("TASK::TASK_LEAVE_ANY_VEHICLE", "h,i32,i32->", g, 0, 0)
	end
	log("fire unit: water cannon off (" .. why .. "): the driver gets out to hose")
end

local function cannon_poll(u: Unit, tt: Blaze): boolean
	local sc = u.scene
	local g, truck = sc.gunner, u.car
	if g == nil then return false end
	if not alive(g) or not valid(truck) then
		cannon_off(u, "no driver or truck")
		return false
	end
	local ok_in, seated = call("PED::IS_PED_SITTING_IN_VEHICLE", "h,h->b", g, truck)
	if not ok_in or seated ~= true then
		cannon_off(u, "the driver isn't in the truck")
		return false
	end
	if not sc.cannon_checked then
		sc.cannon_checked = true
		local wb = buffer.create(8)
		local ok_w, has = call("WEAPON::GET_CURRENT_PED_VEHICLE_WEAPON", "h,buf->b", g, wb)
		local w = buffer.readu32(wb, 0)
		log(string.format("fire unit: the truck's weapon: %s (%08X)", tostring(ok_w and has), w))
		if not ok_w or has ~= true then
			cannon_off(u, "the truck has no weapon for him")
			return false
		end
	end
	local tx, ty = position(truck :: string)
	if tx == nil or ty == nil or dist(tx, ty, tt.x, tt.y) > HOSE.cannon_m then
		if sc.cannon_on then
			sc.cannon_on = false
			call("TASK::CLEAR_PED_TASKS", "h,b->", g, false)
		end
		return false
	end
	if sc.cannon_at == nil or C.time.now - sc.cannon_at >= HOSE.cannon_again_s or sc.cannon_target ~= tt then
		sc.cannon_at, sc.cannon_target = C.time.now, tt
		if not sc.cannon_said then
			sc.cannon_said = true
			log(string.format("fire unit: water cannon on a fire %.0f m from the truck", dist(tx, ty, tt.x, tt.y)))
		end
		call("TASK::TASK_VEHICLE_SHOOT_AT_COORD", "h,v3,f32->", g, tt.x, tt.y, tt.z + 0.5, 0.0)
		sc.cannon_on = true
	end
	return true
end

-- The crew walks to a fire, faces it and hoses it (the game's hose
-- scenario); every HOSE.step_s it goes out a ring wider, entities on fire last.
local function hose_poll(u: Unit, ped: string, px: number, py: number, pz: number, n: number)
	local sc = u.scene
	local t: Blaze? = sc.target
	if t ~= nil and C.time.now - sc.find_at >= 2.0 then
		-- Still burning? (else the next one)
		local still = if t.e ~= nil then (valid(t.e) and select(2, call("FIRE::IS_ENTITY_ON_FIRE", "h->b", t.e)) == true)
			else fires_at(t.x, t.y, t.z, HOSE.spot_m + 1) > 0
		if not still or sc.steps >= HOSE.steps + 2 then
			log("fire unit: a fire is out")
			sc.fires_out += 1
			for _, p in u.crew do
				if valid(p) then call("TASK::CLEAR_PED_TASKS", "h,b->", p, false) end
			end
			sc.target, t = nil, nil
		end
	end
	if t == nil then
		sc.find_at = C.time.now
		local best, best_d = nil, math.huge
		local cx, cy = position(u.crew[1] or ped)
		cx, cy = cx or px, cy or py
		for _, b in burning(u, ped, px, py, pz) do
			local d = dist(b.x, b.y, cx :: number, cy :: number)
			if d < best_d then best, best_d = b, d end
		end
		if best == nil then return end
		t = best
		sc.target, sc.target_at, sc.steps, sc.step_at, sc.hosing = best, C.time.now, 0, C.time.now, {}
		log(string.format("fire unit: going to %s %.0f m away", if best.e ~= nil then "something on fire" else "a fire", best_d))
		for i, p in u.crew do
			if alive(p) and p ~= sc.gunner then
				local off = (i - 1) * 2.5 - 1.25
				call("TASK::TASK_GO_TO_COORD_ANY_MEANS", "h,v3,f32,h,b,u32,f32->", p, best.x + off, best.y - 3.0, best.z,
					2.0, EMPTY_HANDLE, false, 0, -1.0)
			end
		end
	end
	local tt = t :: Blaze
	-- Close enough (or walked long enough): face it and hose it.
	local hosing = if cannon_poll(u, tt) then 1 else 0
	for _, p in u.crew do
		if alive(p) and p ~= sc.gunner then
			local x, y = position(p :: string)
			local close = x ~= nil and y ~= nil and dist(x, y, tt.x, tt.y) <= HOSE.near_m
			if (close or C.time.now - sc.target_at >= HOSE.walk_s) and not sc.hosing[p] then
				sc.hosing[p] = true
				call("TASK::TASK_TURN_PED_TO_FACE_COORD", "h,v3,i32->", p, tt.x, tt.y, tt.z, 1000)
				if x ~= nil and y ~= nil then
					local face = math.atan2(-(tt.x - x), tt.y - y) -- headings are radians in this game
					call("TASK::TASK_START_SCENARIO_IN_PLACE_HASH", "h,u32,i32,b,u32,f32,b->", p, HOSE.scenario, -1, true, 0, face, false)
				end
				if not sc.said_hose then
					sc.said_hose = true
					log("fire unit: hosing it down")
				end
			end
			if sc.hosing[p] then hosing += 1 end
		end
	end
	if hosing > 0 and C.time.now - sc.step_at >= HOSE.step_s then
		sc.step_at, sc.steps = C.time.now, sc.steps + 1
		call("FIRE::STOP_FIRE_IN_RANGE", "v3,f32->", tt.x, tt.y, tt.z, math.min(sc.steps, HOSE.steps) * 2.0)
		if tt.e ~= nil and sc.steps >= 2 and valid(tt.e) then
			call("FIRE::STOP_ENTITY_FIRE", "h,b,b->", tt.e, false, false)
		end
		if sc.steps >= 2 then
			-- A car's own fire isn't a fire on the ground: the hose puts out cars on fire
			-- by the spot too (live 2026-12-19 a burning car outlasted 14 ground fires).
			for v in near(VEHICLES, tt.x, tt.y, tt.z, HOSE.near_m + 2) do
				local _, on = call("FIRE::IS_ENTITY_ON_FIRE", "h->b", v)
				if on == true then
					call("FIRE::STOP_ENTITY_FIRE", "h,b,b->", v, false, false)
					log("fire unit: a car on fire put out")
				end
			end
		end
	end
end

local function fire_poll(u: Unit, ped: string, px: number, py: number, pz: number): boolean
	local sc = u.scene
	if u.polls % 2 ~= 0 then return sc.burning == true end
	local site = sc.site
	local n = math.max(fires_at(site.x, site.y, site.z, FIRE_M), fires_at(px, py, pz, FIRE_M))
	-- The player only counts for a scene that follows the player; a crew at a
	-- fixed site looks after fires there, not a fire on the player elsewhere.
	local you_burn = false
	if u.site == nil then
		local _, on = call("FIRE::IS_ENTITY_ON_FIRE", "h->b", ped)
		you_burn = on == true
	end
	local others_burn = false
	if n == 0 and you_burn ~= true and (sc.target == nil or sc.target.e == nil) and OPT.hose
		and C.time.now - (sc.scan_at or -99) >= 4.0 then
		sc.scan_at = C.time.now -- a car or someone on fire with no fire on the ground
		others_burn = #burning(u, ped, px, py, pz) > 0
	end
	if n == 0 and you_burn ~= true and not others_burn and (sc.target == nil or sc.target.e == nil) then
		if sc.burning then
			log("fire unit: the fire is out")
			for _, p in u.crew do
				if valid(p) then call("TASK::CLEAR_PED_TASKS", "h,b->", p, false) end
			end
		end
		sc.burning, sc.target = false, nil
		if sc.acted then u.doing = "fire's out" end
		return false
	end
	if not sc.burning then
		log(string.format("fire unit: %d fires near you", n))
		sc.burning, sc.step, sc.step_at, sc.burn_from, sc.fires_out, sc.find_at = true, 0, C.time.now, C.time.now, 0, C.time.now
		if not OPT.hose then
			for i, p in u.crew do
				if alive(p) then
					if u.site ~= nil then
						-- Fixed-site scene: walk to the site, not to the player.
						call("TASK::TASK_GO_TO_COORD_ANY_MEANS", "h,v3,f32,h,b,u32,f32->", p, px, py, pz, 2.0, EMPTY_HANDLE, false, 0, -1.0)
					else
						call("TASK::TASK_GO_TO_ENTITY", "h,h,i32,f32,f32->", p, ped, -1, 3.0 + i, 2.0)
					end
				end
			end
		end
	end
	sc.acted, sc.quiet_since = true, C.time.now
	u.doing = "on the fire"
	if OPT.hose then
		hose_poll(u, ped, px, py, pz, n)
		if C.time.now - sc.burn_from >= HOSE.give_up_s and not sc.swept then
			sc.swept = true
			log("fire unit: put out what was left")
			call("FIRE::STOP_FIRE_IN_RANGE", "v3,f32->", site.x, site.y, site.z, FIRE_M)
			call("FIRE::STOP_FIRE_IN_RANGE", "v3,f32->", px, py, pz, FIRE_M)
			local things = 0
			for _, b in burning(u, ped, px, py, pz) do
				if b.e ~= nil and valid(b.e) then
					call("FIRE::STOP_ENTITY_FIRE", "h,b,b->", b.e, false, false)
					things += 1
				end
			end
			if things > 0 then log(string.format("fire unit: %d things on fire put out too", things)) end
		end
		return true
	end
	-- Without the hose: the crew works it from the near side out, a ring every few seconds.
	if C.time.now - sc.step_at >= 4.0 then
		sc.step, sc.step_at = sc.step + 1, C.time.now
		local r = math.min(8.0 + sc.step * 8.0, FIRE_M)
		local cx, cy, cz = px, py, pz
		local fx, fy, fz = position(u.crew[1] or ped)
		if fx ~= nil and fy ~= nil and fz ~= nil then cx, cy, cz = fx, fy, fz end
		call("FIRE::STOP_FIRE_IN_RANGE", "v3,f32->", cx, cy, cz, r)
		call("FIRE::STOP_FIRE_IN_RANGE", "v3,f32->", site.x, site.y, site.z, r)
		if sc.step >= 8 then
			call("FIRE::STOP_FIRE_IN_RANGE", "v3,f32->", px, py, pz, FIRE_M)
		end
	end
	return true
end

local function ems_done(u: Unit)
	for _, m in u.crew do stand_up(m) end
end

local function ems_poll(u: Unit, ped: string, px: number, py: number, pz: number): boolean
	local sc = u.scene
	-- A unit sent to a fixed site (a waypoint scene) looks after people there,
	-- not after the player, who may be in another part of the map.
	local at_site = u.site ~= nil
	local patient = sc.patient
	if patient ~= nil and not valid(patient) then
		ems_done(u)
		sc.patient, patient = nil, nil
	end
	if patient == nil and u.polls % 2 == 0 then
		-- Who the call was about first (named), then you, then the nearest hurt or
		-- fallen person by you or by where you called from (the game's lists).
		local function hurt(p: string): boolean
			if not alive(p) then return valid(p) end
			local ph, pm = health(p)
			return ph ~= nil and pm ~= nil and ph < pm * HURT_SHARE
		end
		-- Treat the player, officers and unarmed civilians, not armed suspects
		-- in an ongoing fight: medics should not kneel on enemies.
		local function treatable(p: string): boolean
			if p == ped then return true end
			local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
			if cop == true then return true end
			local _, armed = call("WEAPON::IS_PED_ARMED", "h,i32->b", p, 7)
			return armed ~= true
		end
		local named = u.patient
		if named ~= nil and not sc.done[named] then
			local ok_v, x, y = valid(named), position(named)
			local ph, pm = health(named)
			if ok_v and hurt(named) and treatable(named) then
				patient = named
				log("ems unit: the person the call was about")
			elseif not u.why_not then
				u.why_not = true -- why not, once (live run 6 it was never taken)
				log(string.format("ems unit: the person the call was about is not taken: valid %s, alive %s, health %s of %s, %s m from you",
					tostring(ok_v), tostring(alive(named)), tostring(ph), tostring(pm),
					if x ~= nil and y ~= nil then string.format("%.0f", dist(x, y, px, py)) else "?"))
			end
		end
		local h, m = health(ped)
		if patient == nil and not at_site and alive(ped) and h ~= nil and m ~= nil and h < m and not sc.done[ped] then
			patient = ped
		end
		if patient == nil then
			local best_d = math.huge
			local spots = { { px, py, pz } }
			local at = u.call_at
			if not at_site and at ~= nil and dist(at[1], at[2], px, py) > 10 then table.insert(spots, at) end
			for _, c in spots do
				for _, p in people_near(c[1], c[2], c[3], FIRE_M, ped) do
					if not sc.done[p] and hurt(p) and treatable(p) then
						local x, y = position(p)
						if x ~= nil and y ~= nil and dist(x, y, px, py) < best_d then
							patient, best_d = p, dist(x, y, px, py)
						end
					end
				end
			end
		end
		if patient ~= nil then
			sc.patient, sc.care_from, sc.step_at, sc.since_patient, sc.hold = patient, nil, C.time.now - 99, C.time.now, nil
			sc.kneeling = false
			sc.kneeled = {}
			log("ems unit: " .. (if patient == ped then "seeing to you" else if alive(patient) then "a hurt person" else "someone down"))
		end
	end
	if patient == nil then
		if sc.acted then u.doing = "all treated" end
		return false
	end
	sc.acted, sc.quiet_since = true, C.time.now
	local x, y = position(patient)
	local reached = false
	for _, m in u.crew do
		local mx, my = position(m or "")
		if m ~= nil and mx ~= nil and my ~= nil and x ~= nil and y ~= nil and dist(mx, my, x, y) <= REACH_M then reached = true end
	end
	if not reached then
		if sc.kneeling then ems_done(u); sc.kneeling = false end -- the patient moved off
		u.doing = if patient == ped then "coming to you" else "to a patient"
		if C.time.now - sc.step_at >= 3.0 then
			sc.step_at = C.time.now
			for i, m in u.crew do
				if alive(m) then call("TASK::TASK_GO_TO_ENTITY", "h,h,i32,f32,f32->", m, patient, -1, 1.0 + i * 0.6, 2.0) end
			end
		end
		if sc.care_from == nil and C.time.now - (sc.since_patient or C.time.now) > 40 then
			sc.done[patient], sc.patient = true, nil -- can't get there
		end
		sc.since_patient = sc.since_patient or C.time.now
		return true
	end
	sc.care_from = sc.care_from or C.time.now
	u.doing = if patient == ped then "treating you" else "treating"
	-- Each medic by them kneels once, facing the patient; replaying the pickup
	-- clip gives them again each time it ends looks like repeated crouching
	-- and standing, so the clip is only started once per patient and medic.
	if OPT.kneel and x ~= nil and y ~= nil then
		sc.kneeled = sc.kneeled or {}
		for _, m in u.crew do
			local mx, my = position(m or "")
			if alive(m) and mx ~= nil and my ~= nil and dist(mx, my, x, y) <= REACH_M + 1.0 then
				if not sc.kneeled[m] then
					if kneel(m :: string, x, y) then
						sc.kneeled[m] = true
						if not sc.kneeling then
							sc.kneeling = true
							log("ems unit: kneeling by the patient")
						end
					end
				end
			end
		end
	end
	if alive(patient) then
		local h = health(patient)
		if h ~= nil then
			if sc.hold == nil or h > sc.hold then
				sc.hold = h
			elseif h < sc.hold then
				call("ENTITY::SET_ENTITY_HEALTH", "h,i32,h,b,b->", patient, sc.hold, EMPTY_HANDLE, false, false)
			end
		end
	end
	if C.time.now - sc.care_from >= CARE_S then
		if alive(patient) then
			if patient ~= ped then call("PED::REVIVE_INJURED_PED", "h->", patient) end
			local _, m = health(patient)
			if m ~= nil then call("ENTITY::SET_ENTITY_HEALTH", "h,i32,h,b,b->", patient, m, EMPTY_HANDLE, false, false) end
			log("ems unit: patient treated")
			sc.treated = (sc.treated or 0) + 1
		else
			log("ems unit: pronounced dead")
		end
		ems_done(u)
		sc.done[patient], sc.patient, sc.care_from, sc.since_patient, sc.kneeling = true, nil, nil, nil, false
	end
	return true
end

F.kneel_ready = kneel_ready
F.kneel = kneel
F.stand_up = stand_up
F.ems_done = ems_done
F.fire_poll = fire_poll
F.ems_poll = ems_poll
return F
