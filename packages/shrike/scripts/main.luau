-- Shrike for GTA VI (VISE): a "911" app and contact on the phone. Open it and pick
-- Police, Fire or Ambulance, or call the Tow Truck contact.
-- Phone call UI draws to the phone's own render target; dispatch, police,
-- fire/EMS, tow and all other logic live in modules under scripts/lib.

local C = require("@/core")
local Doors = require("@/doors")
local D = require("@/data")
local M = require("@/dispatch")
local P = require("@/police")
local F = require("@/fire_ems")
local T = require("@/tow")
local U = require("@/phone_ui")
local Dir = require("@/director")
-- One read-only entry to every number the behaviour depends on: the gameplay
-- tuning (core.TUNING) and the director's pacing (director.CONFIG). Both are
-- held by reference, never copied, so every number still has exactly one
-- home; the Rust Core maps this to one Config { tuning, director } struct and
-- Extend reads the same table instead of importing core and director itself.
C.CONFIG = { tuning = C.TUNING, director = Dir.CONFIG }
type Unit = any
local TACTICAL_SET, LOADOUT = M.TACTICAL_SET, M.LOADOUT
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
local STUCK_WALK_M = C.STUCK_WALK_M
local COP_REL = 0xA49E591C -- joaat("COP"): the game's police relationship group
local pair_of = C.pair_of
local alive = C.alive
local crew_of_any = C.crew_of_any
local people_near = C.people_near
local health = C.health
local fires_at = C.fires_at
local weapon_heat = C.weapon_heat
local law_state = C.law_state
local wanted_state = C.wanted_state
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
local ACTIVE_M = C.ACTIVE_M
local KEEP_S = C.KEEP_S
local DRIVE_FLAGS = C.DRIVE_FLAGS
local DRIVE_V = C.DRIVE_V
local STOP_V = C.STOP_V
local STUCK_S = C.STUCK_S
local STUCK_M = C.STUCK_M
local WALK_M = C.WALK_M
local TOW_V = C.TOW_V
local WANDER_FLAGS = C.WANDER_FLAGS
local AGAIN_S = C.AGAIN_S
local THREAT_M = C.THREAT_M
local THREAT_FAR_M = C.THREAT_FAR_M
local THREAT_COOL_S = C.THREAT_COOL_S
local SEARCH_S = C.SEARCH_S
local SEARCH_M = C.SEARCH_M
local SEARCH_TASK_S = C.SEARCH_TASK_S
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
local SERVICES = D.SERVICES
local MEDICS = D.MEDICS
local MECHANIC = D.MECHANIC
local place_kind = D.place_kind

-- Police stop short of the fight and walk in; EMS and fire stage farther out
-- while shots are still being fired, then move in once the scene is safe.
local POLICE_STOP_M = 50.0
local SWAT_STOP_M = 55.0
local EMS_STAGE_M = 105.0
local EMS_SAFE_R = 50.0
local EMS_STAGE_TIMEOUT = 120.0

-- Distraction units work around their fixed site (the map waypoint) instead of
-- the player: drives, scans, searches and the retreat check all use that point.
local function anchor_of(u: Unit, px: number, py: number, pz: number): (number, number, number)
	local s = u.site
	if s ~= nil then return s.x, s.y, s.z end
	return px, py, pz
end

local K9_MODEL = "0x9358E3A84ADD3C63" -- Belgian Malinois (VISE ped catalog)

-- Bring out one scripted police dog when SWAT/NOOSE dismounts. The dog spawns
-- beside the handler (animals do not ride in our Lua cars), then P.police_poll
-- sends it at live threats or keeps it with the handler.
local function k9_tick(u: Unit)
	if OPT.k9 ~= true or (u.role ~= "swat" and u.role ~= "noose") then return end
	-- Coast Guard boats are officers only: no K9 on a boat, as in the game.
	if u.boat == true or u.role == "boat" then u.k9_done = true; return end
	if u.k9_done == true then return end
	if u.k9 ~= nil then
		if not valid(u.k9) or not alive(u.k9) then
			if valid(u.k9) then M.free_script_entity(u.k9) end
			u.k9 = nil
			u.k9_done = true
			log("k9 unit: the police dog is down")
		end
		return
	end
	local handler = nil
	for _, o in u.crew do
		if alive(o) then handler = o :: string; break end
	end
	if handler == nil then return end
	local hx, hy, hz = position(handler)
	if hx == nil or hy == nil or hz == nil then return end
	-- Wait until the handler is on dry land: a dog brought out in the water
	-- cannot move or follow (NOOSE/SWAT boats land first).
	if M.in_water(hx, hy, hz) then return end
	local kind = C.ped_type
	if kind == nil then return end
	if u.k9_at == nil then
		-- Bring the dog out on dry ground beside the handler (the first dry
		-- heading wins), not in the water next to a shoreline or a pier edge.
		local kx, ky = hx + 1.4, hy
		for i = 0, 7 do
			local a = i * math.pi / 4
			local sx, sy = hx + math.cos(a) * 1.6, hy + math.sin(a) * 1.6
			if not M.in_water(sx, sy, hz) then kx, ky = sx, sy; break end
		end
		u.k9_hx, u.k9_hy, u.k9_hz = hx, hy, hz
		u.k9_before = near(kind, hx, hy, hz, FIND_M)
		u.k9_at = u.polls
		u.k9_model = K9_MODEL
		call("STREAMING::REQUEST_MODEL", "u64->", K9_MODEL)
		call("VISE::_CREATE_PED", "u64,v3,f32->i32", K9_MODEL, kx, ky, hz, u.heading)
		log(string.format("%s unit: a police dog is being brought out", u.role == "noose" and "NOOSE" or "SWAT"))
		return
	end
	for p, model in near(kind, u.k9_hx, u.k9_hy, u.k9_hz, FIND_M) do
		if u.k9_before[p] == nil and string.upper(model) == string.upper(K9_MODEL) then
			u.k9 = p
			u.k9_before = nil
			M.show_crew(p, "k9", 1)
			call("PED::_BLOCK_PED_CLEANUP_FOR_TIME", "h,f32->", p, KEEP_S)
			-- A scripted dog flees gunfire like any passer-by - it ran off the
			-- moment a fight started. Same combat setup as the officers, the COP
			-- relationship group so the crew is friendly, and event blocking on:
			-- from here the dog only does what the K9 block in police_poll tasks.
			if u.scene ~= nil then P.police_ready(u.scene, p) end
			call("PED::SET_PED_RELATIONSHIP_GROUP_HASH", "h,u32->", p, COP_REL)
			call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", p, true)
			call("PED::SET_PED_COMBAT_ATTRIBUTES", "h,i32,b->", p, C.ALWAYS_FLEE, false)
			call("PED::SET_PED_FLEE_ATTRIBUTES", "h,i32,b->", p, C.NEVER_FLEE, true)
			log(string.format("%s unit: K9 police dog on scene with the handler", u.role == "noose" and "NOOSE" or "SWAT"))
			return
		end
	end
	if u.polls - (u.k9_at or 0) > 20 then
		u.k9_done = true
		u.k9_before = nil
		if u.k9_model ~= nil then
			call("STREAMING::SET_MODEL_AS_NO_LONGER_NEEDED", "u64->", u.k9_model)
			u.k9_model = nil
		end
		log("k9 unit: the police dog did not appear")
	end
end

-- True when someone hostile is still shooting or fighting near the scene.
local function shots_near(x: number, y: number, z: number, exclude: string, inc: any): boolean
	-- A live Shrike police scene already tracks its threats: if the same scene
	-- still has a fight, rescue crews wait, even when the shooters are a bit
	-- farther than the local scan radius. A fight in another area does not hold
	-- this scene's crews back.
	for _, v in C.units_in(inc, "police") do
		if v.scene ~= nil and not v.scene.ended then
			if v.scene.had_threat == true or next(v.scene.threats) ~= nil then return true end
		end
	end
	for _, p in people_near(x, y, z, EMS_SAFE_R, exclude) do
		if alive(p) then
			local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
			if cop ~= true then
				local _, shooting = call("PED::IS_PED_SHOOTING", "h->b", p)
				if shooting == true then return true end
				local hot = false
				local _, on_you = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, exclude)
				if on_you == true then hot = true end
				if not hot then
					for _, v in C.units_in(inc, "police") do
						if v.phase == "out" or v.phase == "drive" then
							for _, o in v.crew do
								if alive(o) then
									local _, c = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, o :: string)
									if c == true then hot = true; break end
								end
							end
						end
						if hot then break end
					end
				end
				if hot then return true end
			end
		end
	end
	return false
end

-- Another scene still in a fight: the nearest other incident whose police
-- scene has live threats right now. Used when this unit's own scene is cleared,
-- so its crew drives over to help there instead of leaving. Returns the
-- incident, its live threat count and the distance from (px, py) to the fight.
local function support_target(u: Unit, px: number, py: number): (any?, number, number)
	local now = C.time.now
	local best, best_d, best_n = nil, math.huge, 0
	for _, inc in C.incidents do
		if inc ~= u.incident then
			for _, v in C.units_in(inc, "police") do
				if v.phase == "out" and v.scene ~= nil and not v.scene.ended then
					local n, lx, ly = 0, nil, nil
					for p, at in v.scene.threats do
						if now - at <= 8.0 and alive(p) then
							local x, y = position(p)
							if x ~= nil and y ~= nil then
								n += 1
								lx, ly = x, y
							end
						end
					end
					if n > 0 and lx ~= nil then
						local d = dist(px, py, lx :: number, ly :: number)
						if d < best_d then best, best_d, best_n = inc, d, n end
					end
				end
			end
		end
	end
	return best, best_n, best_d
end

-- True while the crew has something to do.
local function scene_poll(u: Unit, ped: string, px: number, py: number, pz: number): boolean
	if u.scene == nil then M.scene_start(u, ped, px, py, pz) end
	local key = u.svc.key
	if key == "police" then return P.police_poll(u, ped, px, py, pz) end
	if key == "fire" then return F.fire_poll(u, ped, px, py, pz) end
	return F.ems_poll(u, ped, px, py, pz)
end

-- Body armour, on the 1.0.2.1 natives that really carry it: the six body-part
-- zones 0..5 via PED::_FORCE_SET_PED_ARMOUR_ON_BODY_PART ("h,f32,i32,b->",
-- verified by VISE's validator). PED::SET_PED_ARMOUR is NOT armour in this
-- build: it is a repurposed CPedECS_C3E timer native, so the tactical officers
-- spawned with no armour at all while the log said they had 100.
local function set_armour(p: string, value: number)
	for zone = 0, 5 do
		call("PED::_FORCE_SET_PED_ARMOUR_ON_BODY_PART", "h,f32,i32,b->", p, value, zone, false)
	end
end

local function unit_poll(u: Unit, ped: string)
	u.polls += 1
	if u.delay_backup ~= nil and C.time.now >= u.delay_backup then
		u.delay_backup = nil
		-- Foot units at a roadless waypoint do not call a car backup that cannot spawn.
		if u.svc.key == "police" and u.foot ~= true then M.send_extra("backup", nil, u.incident) end
	end
	local px, py, pz = position(ped)
	if px == nil or py == nil or pz == nil then
		return
	end
	local ax, ay, az = anchor_of(u, px, py, pz)
	-- The furthest a scene may run from the player. A normal call anchors on
	-- you and never trips this; a waypoint scene does, and past ACTIVE_M it is
	-- handed back to the game - released, not deleted - so it keeps going as
	-- ambient traffic the game culls, instead of being polled for the rest of
	-- the session. 0 turns the rule off.
	if ACTIVE_M > 0 and dist(ax, ay, px, py) > ACTIVE_M then
		M.finish(u, string.format("out of the active range (%.0f m from you)", dist(ax, ay, px, py)), true)
		return
	end
	local svc = u.svc
	if u.phase == "load" then
		local all = true
		if u.foot ~= true then
			local ok, loaded = call("STREAMING::HAS_MODEL_LOADED", "u64->b", u.car_model)
			all = all and ok and loaded == true
		end
		for _, m in u.crew_models do
			local ok, loaded = call("STREAMING::HAS_MODEL_LOADED", "u64->b", m)
			all = all and ok and loaded == true
		end
		if not all then
			-- Heavy models that don't come: SWAT models come in their place.
			if u.polls % 10 == 0 and u.role ~= nil then
				local alt = if u.role == "noose" then { M.SWAT_MODELS[1], M.SWAT_MODELS[2], M.SWAT_MODELS[1], M.SWAT_MODELS[2] }
					elseif u.role == "air" then { M.SWAT_MODELS[1], M.SWAT_MODELS[2], M.SWAT_MODELS[1] } else nil
				if alt ~= nil and u.crew_models[1] ~= alt[1] then
					u.crew_models = alt
					log(u.role .. " unit: its crew did not load, SWAT models come instead")
					for _, m in alt do
						call("STREAMING::REQUEST_MODEL", "u64->", m)
						if u.requested ~= nil then table.insert(u.requested, m) end
					end
				end
			end
			local fb = u.fallbacks
			if u.polls % 10 == 0 and fb ~= nil and #fb > 0 then
				u.crew_models = table.remove(fb, 1)
				log(string.format("%s unit: its crew did not load, %s come instead", svc.key,
					if u.crew_models == MEDICS then "medical staff" elseif u.crew_models == MECHANIC then "a mechanic"
					else "Vice-Dale's firefighters"))
				for _, m in u.crew_models do
					call("STREAMING::REQUEST_MODEL", "u64->", m)
					if u.requested ~= nil then table.insert(u.requested, m) end
				end
			end
			if u.polls > 40 then M.finish(u, "the models did not load") end
			return
		end
		-- Foot units (a waypoint with no road within reach): the officers walk in
		-- at the site itself, with no patrol car.
		if u.foot == true then
			local kind = C.ped_type
			if kind == nil then M.finish(u, "no list of people"); return end
			local sx, sy, sz = ax, ay, az
			-- Stand the officers on the closest walkable navmesh point (when
			-- there is one): the terrain query under an overpass can answer
			-- with the deck above, which would drop them on the overpass.
			local s = if u.distraction == true then M.waypoint_survey(ax, ay, az) else nil
			if s ~= nil and s.nav_x ~= nil and s.nav_y ~= nil and s.nav_z ~= nil then
				sx, sy, sz = s.nav_x, s.nav_y, s.nav_z
				if u.site ~= nil then
					u.site.x, u.site.y, u.site.z = sx, sy, sz + 0.5
				end
			else
				local gz = C.ground_z(sx, sy)
				if gz ~= nil then
					sz = gz
					-- The scene anchors on the waypoint's own height; put it on the terrain.
					if u.site ~= nil then u.site.z = gz + 0.5 end
				end
			end
			u.x, u.y, u.z, u.spawn_z, u.heading = sx, sy, sz + 0.5, sz + 0.5, math.random() * math.pi * 2
			u.before = near(kind, sx, sy, u.spawn_z, FIND_M)
			for i, m in u.crew_models do
				local a = u.heading + i * 2.1
				local ox, oy = sx + math.cos(a) * (5.0 + i * 1.8), sy + math.sin(a) * (5.0 + i * 1.8)
				local oz = C.ground_z(ox, oy)
				if oz ~= nil and math.abs(oz - sz) > 4.0 then oz = nil end
				call("VISE::_CREATE_PED", "u64,v3,f32->i32", m, ox, oy, (if oz ~= nil then oz else sz) + 0.5, u.heading)
			end
			u.phase, u.polls = "crew", 0
			log(string.format("police unit: no road within reach of the waypoint, %d officers go in on foot", #u.crew_models))
			return
		end
		-- A refused car (-1: the game's car limit near you is full, live 2026-12-19 after a
		-- big fire) is asked for again at another road every 2 s, for up to 45 s.
		if u.refused ~= nil and u.polls - u.refused < 4 then return end
		if u.role == "boat" or u.boat == true then
			-- Coast Guard: starts on open water near the scene, not on a road.
			if not M.spawn_water_point(u, ax, ay, az) then
				if u.polls > 20 then M.finish(u, "no water found near the scene") end
				return
			end
		elseif not M.spawn_point(u, ax, ay, az) then
			if u.polls > 20 then M.finish(u, "no road found near the scene") end
			return
		end
		-- Air support is made in the air above that road, not on it: no ground
		-- collision on spawn and no teleport through roofs on the way.
		local sz = if u.role == "air" then u.z + 65.0 else u.z
		u.spawn_z = sz
		u.before = near(VEHICLES, u.x, u.y, sz, FIND_M)
		local ok, r = call("VISE::_CREATE_VEHICLE", "u64,v3,f32->i32", u.car_model, u.x, u.y, sz, u.heading)
		if ok and r == 1 then
			u.phase, u.polls, u.refused = "car", 0, nil
			log(string.format("%s unit: car asked for %.0f m away%s", svc.key, dist(u.x, u.y, ax, ay),
				if math.abs(u.z - az) > 5.0 then string.format(", height %.0f vs site %.0f", u.z, az) else ""))
		elseif not ok or u.polls > 90 then
			M.finish(u, "the game didn't take the car (" .. tostring(r) .. ")")
		elseif r ~= 0 then
			if u.refused == nil then
				log(string.format("%s unit: the game refused the car (%s): asking again at other roads", svc.key, tostring(r)))
			end
			u.refused = u.polls
		end
	elseif u.phase == "car" then
		local want = string.upper(u.car_model)
		local sz = u.spawn_z or u.z
		for car, model in near(VEHICLES, u.x, u.y, sz, FIND_M) do
			if model == want and u.before[car] == nil then
				u.car = car
				if u.preset ~= nil then
					call("VEHICLE::_APPLY_VEHICLE_PRESET_BY_HASH", "h,u32->", car, u.preset)
				end
				if u.look ~= nil then
					D.start_look(car, u.look :: { number }) -- the area's livery, after the preset
				end
				if u.role == "air" then
					-- Hold it at altitude until the pilot is in, so it cannot fall.
					call("ENTITY::FREEZE_ENTITY_POSITION", "h,b->", car, true)
				end
				call("VEHICLE::SET_VEHICLE_ENGINE_ON", "h,b,b,b->", car, true, true, false)
				local kind = C.ped_type
				u.before = if kind ~= nil then near(kind, u.x, u.y, sz, FIND_M) else {}
				local rx, ry = -math.sin(u.heading), math.cos(u.heading) -- the car's way (as road() turns it)
				for i, m in u.crew_models do
					local off = 3.0 + (i - 1) * 1.5
					call("VISE::_CREATE_PED", "u64,v3,f32->i32", m, u.x + rx * off, u.y + ry * off, sz, u.heading)
				end
				u.phase, u.polls = "crew", 0
				return
			end
		end
		if u.polls > 20 then M.finish(u, "the car did not appear") end
	elseif u.phase == "crew" then
		local foot = u.foot == true
		local car = u.car
		if not foot and not valid(car) then M.finish(u, "the car is gone"); return end
		local kind = C.ped_type
		if kind == nil then M.finish(u, "no list of people"); return end
		local sz = u.spawn_z or u.z
		for p, model in near(kind, u.x, u.y, sz, FIND_M) do
			if u.before[p] == nil and table.find(u.crew, p) == nil then
				for i, m in u.crew_models do
					if u.crew[i] == nil and string.upper(m) == model and u.crew[i] == nil then
						u.crew[i] = p
						M.show_crew(p, svc.key, i)
						if svc.key == "police" then
							-- In the COP relationship group: gangs that hate the police
							-- react to them, and the waypoint scan can tell who is
							-- hostile to the police (not only to the player).
							call("PED::SET_PED_RELATIONSHIP_GROUP_HASH", "h,u32->", p, COP_REL)
							call("PED::SET_PED_RELATIONSHIP_GROUP_DEFAULT_HASH", "h,u32->", p, COP_REL)
						end
						if u.role == "swat" or u.role == "noose" then
							call("WEAPON::_GIVE_WEAPON_COLLECTION_TO_PED", "h,u32,u32->", p, TACTICAL_SET, LOADOUT)
							-- Tactical officers are armoured: they hold a fight
							-- long enough for the rest of the response to arrive.
							set_armour(p, 100)
							call("PED::SET_PED_MAX_HEALTH", "h,i32->", p, 300)
							call("ENTITY::SET_ENTITY_HEALTH", "h,i32,h,b,b->", p, 300, EMPTY_HANDLE, false, false)
						elseif svc.key == "police" then
							-- Second officer carries the trunk shotgun; at a waypoint (an
							-- armed response to a disturbance, not a traffic call) the
							-- driver takes one too instead of the sidearm.
							if (u.role == nil or u.role == "backup") and (i == 2 or (u.distraction == true and i == 1)) then
								local okg, given = call("VISE::_GIVE_ITEM_TO_PED", "h,u32,i32->i32", p, 0x2E40179C, 1) -- Girardi AZ1200
								if not okg or given == 0 then
									log("police unit: the patrol shotgun item was not accepted by the game")
								else
									-- Record it: draw_weapon selects what was given, and the
									-- game's own "best weapon" answer ranks the pistol first,
									-- so without this the shotgun never left the trunk.
									P.mark_given(p, 0x2E40179C)
								end
								set_armour(p, 50)
							else
								-- Sidearm: scripted patrol officers spawn unarmed, so
								-- without one they show empty hands until an attack
								-- task makes the game hand them a gun.
								local okp, given = call("VISE::_GIVE_ITEM_TO_PED", "h,u32,i32->i32", p, 0x63701876, 1) -- Duke 1922
								if not okp or given == 0 then
									log("police unit: the patrol sidearm item was not accepted by the game")
								else
									P.mark_given(p, 0x63701876)
								end
							end
						end
						if not foot then call("PED::SET_PED_INTO_VEHICLE", "h,h,i32->", p, car, svc.seats[i]) end
						call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", p, true)
						call("PED::_BLOCK_PED_CLEANUP_FOR_TIME", "h,f32->", p, KEEP_S)
						break
					end
				end
			end
		end
		local n = 0
		for i = 1, #u.crew_models do
			if u.crew[i] ~= nil then n += 1 end
		end
		if n == #u.crew_models or (u.polls > 20 and u.crew[1] ~= nil) then
			local driver = u.crew[1]
			if foot then
				u.phase, u.polls, u.since = "out", 0, C.time.now
				if u.scene == nil then M.scene_start(u, ped, ax, ay, az) end
				log(string.format("police unit: crew %d of %d on foot at the waypoint", n, #u.crew_models))
			elseif u.role == "air" then
				call("ENTITY::FREEZE_ENTITY_POSITION", "h,b->", car :: string, false)
				call("VEHICLE::SET_VEHICLE_ENGINE_ON", "h,b,b,b->", car :: string, true, true, false)
				call("VEHICLE::SET_HELI_BLADES_FULL_SPEED", "h->", car :: string)
				u.phase, u.polls, u.since = "out", 0, C.time.now
				if u.scene == nil then M.scene_start(u, ped, ax, ay, az) end
				P.heli_task(u, ax, ay, az + 28.0, 30.0)
				u.doing = if u.distraction then "heading to waypoint" else "heading to you"
				log(string.format("air unit: crew %d of %d, airborne and %s", n, #u.crew_models, u.doing))
			else
				call("PED::SET_DRIVER_ABILITY", "h,f32->", driver, 1.0)
				call("PED::SET_DRIVER_AGGRESSIVENESS", "h,f32->", driver, 1.0)
				call("PED::SET_DRIVER_RACING_MODIFIER", "h,f32->", driver, 1.0)
				if svc.key ~= "tow" and u.role ~= "boat" and u.boat ~= true then M.lights(car :: string, true, true) end
				if u.role == "boat" or u.boat == true then M.boat_drive(u, ax, ay, az) else M.drive_to(u, ax, ay, az) end
				u.phase, u.polls = "drive", 0
				u.doing = if u.distraction then "to waypoint" elseif u.site ~= nil then "to the scene" else "to you"
				log(string.format("%s unit: crew %d of %d, on the way", svc.key, n, #u.crew_models))
			end
		elseif u.polls > 20 then
			M.finish(u, "no driver appeared")
		end
	elseif u.phase == "stage" then
		local car = u.car
		if not valid(car) then M.finish(u, "lost while staging"); return end
		if u.polls % 4 == 0 then u.zone_unsafe = shots_near(ax, ay, az, ped, u.incident) end
		local waited = C.time.now - (u.stage_at or C.time.now)
		if u.zone_unsafe ~= true or waited >= EMS_STAGE_TIMEOUT then
			log(string.format("%s unit: %s, moving in", svc.key,
				if u.zone_unsafe == true then "staging timed out" else "the scene is safe"))
			u.phase, u.polls = "drive", 0
			M.drive_reset(u)
			if valid(u.car) then call("VEHICLE::SET_VEHICLE_HANDBRAKE", "h,b->", u.car, false) end
			M.drive_to(u, ax, ay, az)
		else
			u.doing = "waiting for the scene to be safe"
		end
	elseif u.phase == "drive" then
		if svc.key == "tow" then
			T.tow_poll(u, ped, px, py, pz)
			return
		end
		if u.role == "boat" or u.boat == true then
			M.boat_poll(u, ped, ax, ay, az)
			return
		end
		local car = u.car
		if not valid(car) or not valid(u.crew[1]) then M.finish(u, "lost on the way"); return end
		local cx, cy, cz = position(car :: string)
		if cx == nil or cy == nil then return end
		local flat = dist(cx, cy, ax, ay)
		-- A car on an overpass above (or in a tunnel under) the scene has the
		-- same flat distance on another level: it is not on scene until its
		-- height matches the anchor's, or the terrain under the anchor when
		-- you are upstairs or indoors (the anchor height is yours then).
		local same_level = true
		if cz ~= nil then
			local on_z = math.abs(cz - az) <= 7.0
			if not on_z then
				local gz = C.ground_z(ax, ay)
				on_z = gz ~= nil and math.abs(cz - gz) <= 7.0
			end
			-- An overpass deck is 6-8 m up, so the 7 m above accepts a car
			-- standing on the bridge over the scene and lets the crew out up
			-- there. A car 4-12 m above an anchor that itself sits at street
			-- level is on the deck, not on scene.
			if on_z and cz > az + 4.0 and cz <= az + 12.0 then
				local gz2 = C.ground_z(ax, ay)
				if gz2 ~= nil and math.abs(az - gz2) <= 3.0 then on_z = false end
			end
			same_level = on_z
		end
		-- Mutual aid: this call has nothing to do and a fight is next door;
		-- move the site and let the normal drive logic take the crew there.
		if svc.key == "police" then
			local aid = P.aid_target(u, cx, cy, cz or az)
			if aid ~= nil then
				u.aid_at = C.time.now
				u.site = { x = aid[1], y = aid[2], z = aid[3] }
				u.doing = "mutual aid"
				log(string.format("police unit: mutual aid - a fight %.0f m away, diverting", dist(cx, cy, aid[1], aid[2])))
				M.drive_reset(u)
				return
			end
		end
		local _, speed = call("ENTITY::GET_ENTITY_SPEED", "h->f32", car :: string)
		local stopped = type(speed) ~= "number" or speed <= STOP_V
		-- Fire / EMS stage outside the gunfire until the scene is safe.
		if svc.key == "ems" or svc.key == "fire" then
			if u.polls % 4 == 0 then u.zone_unsafe = shots_near(ax, ay, az, ped, u.incident) end
			if u.zone_unsafe == true and flat <= EMS_STAGE_M then
				call("VEHICLE::SET_VEHICLE_HANDBRAKE", "h,b->", car :: string, true)
				if valid(u.crew[1]) then call("TASK::CLEAR_PED_TASKS", "h,b->", u.crew[1] :: string, false) end
				M.lights(car :: string, true, false)
				u.stage_at = C.time.now
				u.phase = "stage"
				u.doing = "waiting for the scene to be safe"
				log(string.format("%s unit: staging %.0f m out while shots are still being fired", svc.key, flat))
				return
			end
		end
		-- Close and slowed down before they get out (the handbrake and cleared
		-- drive task stop the car); a tank only needs to be near enough to fire.
		-- Police and heavy vans stop 50-55 m out so the fight's traffic does not
		-- trap them; the crew walks in from there. Brake first instead of
		-- slamming the handbrake while the car is still racing in.
		local tactical = u.role == "swat" or u.role == "noose"
		local stop_for_police = svc.key == "police" and u.role ~= "air" and u.role ~= "tank"
		-- Waypoint assault: drive right up to the marker (cars used to stop up to
		-- 50 m out and the crew then had to jog in for half a minute).
		local wp_close_stop = u.distraction == true and OPT.assault ~= false
		-- John Wick CQB: tactical vans drop the crew much closer (24 m instead
		-- of 55 m) so the officers reach the fight in seconds, not a long walk.
		local stop_m = if wp_close_stop then 14.0
			elseif svc.key == "police" then
				(if OPT.john_wick == true then (if tactical then 24.0 else 30.0)
					else (if tactical then SWAT_STOP_M else POLICE_STOP_M))
			else ARRIVE_M
		local slow_now = type(speed) ~= "number" or speed <= 6.0
		if stop_for_police and flat <= stop_m + 10.0 and (type(speed) == "number" and speed > 6.0) and u.polls % 2 == 0 then
			if valid(u.crew[1]) then
				call("TASK::TASK_VEHICLE_TEMP_ACTION", "h,h,i32,i32->", u.crew[1] :: string, car :: string, 27, 1200)
			end
		end
		local police_stop = stop_for_police and (
			(wp_close_stop and flat <= stop_m and (stopped or flat <= 8.0))
			or (not wp_close_stop and (
				(flat <= stop_m and (stopped or slow_now))
				or (flat <= 35.0 and (type(speed) ~= "number" or speed <= 8.0))
				or (stopped and flat <= stop_m + 10.0)
			))
		)
		local other_stop = not stop_for_police and flat <= stop_m and (stopped or flat <= 14.0)
		if (police_stop or other_stop or (u.role == "tank" and flat <= 65.0)) and same_level then
			M.lights(car :: string, true, false) -- lights stay on, the siren stops
			call("VEHICLE::SET_VEHICLE_HANDBRAKE", "h,b->", car :: string, true) -- the car stays put
			-- A fire engine's driver stays at the water cannon (OPT.cannon); a tank's driver stays in it.
			local gunner = if (svc.key == "fire" and OPT.cannon and OPT.hose and #u.crew > 1) or (u.role == "tank" and #u.crew > 0) then u.crew[1] else nil
			for i, p in u.crew do
				if valid(p) and p ~= gunner then
					if i == 1 then call("TASK::CLEAR_PED_TASKS", "h,b->", p :: string, false) end -- its drive task too
					M.show_crew(p :: string, svc.key, i) -- again as they get out
					call("TASK::TASK_LEAVE_ANY_VEHICLE", "h,i32,i32->", p, 0, 0)
				end
			end
			log(string.format("%s unit (%s): on scene after %d s%s", svc.key, u.who or "",
				math.floor(C.time.now - u.since), if tactical then string.format(" (%.0f m from you)", flat) else ""))
			u.phase, u.polls, u.since = "out", 0, C.time.now
			if u.scene == nil then M.scene_start(u, ped, ax, ay, az) end
			-- A call with nothing to find: the search window starts when the crew
			-- is on scene, not when the phone rang. The drive in took 10-40 s of
			-- it, so on a long drive the officers turned round before they had
			-- looked at anything. Set once per scene by the lead unit, so a backup
			-- arriving later cannot keep extending it.
			local sc0 = u.scene
			if svc.key == "police" and sc0 ~= nil and u.lead == true
				and not sc0.acted and not sc0.had_threat and sc0.searched_from ~= true then
				sc0.searched_from = true
				sc0.search_from = C.time.now
				log("police unit: nothing found yet - searching the area before leaving")
			end
			if gunner ~= nil then
				u.scene.gunner = gunner
				if svc.key == "fire" then log("fire unit: the driver stays at the water cannon") end
			end
		else
			-- Waypoint assault: a car that gets close to the marker but cannot
			-- actually reach it (a wall, fence, kerb or another level between)
			-- used to keep ramming or circling before the crew got out. Track
			-- the closest approach: no improvement of 2 m for 4 s while within
			-- 60 m of the waypoint means the car is as close as it will get;
			-- stop it there and go in on foot. This also covers a car wedged
			-- against a wall with its wheels spinning (speed never reads 0).
			-- Only while it is actually crawling or stopped: a car still rolling
			-- toward the marker gains nothing on a detour (the route bends round
			-- a block, a one-way street), and the old rule dropped the crew on
			-- whatever corner it happened to pass - "blocked 60 m" in the log.
			local crawling = type(speed) ~= "number" or speed <= 3.0
			if u.distraction == true and OPT.assault ~= false and flat <= 60.0 and crawling
				and u.role ~= "tank" and u.role ~= "air" then
				if flat < u.drive.best - 2.0 then
					u.drive.best, u.drive.best_at = flat, C.time.now
				elseif C.time.now - u.drive.best_at >= 4.0 then
					M.bail_out(u, ped, ax, ay, az, flat, "blocked")
					return
				end
			else
				u.drive.best, u.drive.best_at = math.huge, 0.0
			end
			-- Waypoint assault: a car that cannot get in (a closed gate, a yard,
			-- a doorway) does not sit there pushing at it. Once the drive has
			-- started (a few polls in, the crew is already in the car) a car
			-- standing still near the waypoint means the way in is blocked: the
			-- crew gets out at once with weapons drawn and walks in.
			if u.distraction == true and OPT.assault ~= false and u.polls > 12
				and flat <= 120.0 and type(speed) == "number" and speed <= 1.0
				and u.role ~= "tank" and u.role ~= "air" then
				-- Regular doors (door registry props): ask the shared door pool
				-- about the doors right around the stopped car and give it a few
				-- seconds to unlock and swing open before getting out on foot.
				-- A door the pool does not recognise (e.g. a sliding track gate)
				-- is simply left to the crew's own navigation once on foot.
				Doors.request(cx, cy, cz, 18.0)
				u.drive.slow += 1
				-- At a fixed waypoint the crew walks in even from a different
				-- level when the car is already this close (a ramp or overpass
				-- beside the marker, or a marker height off the street).
				if u.drive.slow >= 6 and (same_level or (u.distraction == true and flat <= 60.0)) then
					M.bail_out(u, ped, ax, ay, az, flat, "blocked")
					return
				end
			else
				u.drive.slow = 0
			end
			-- The car reached the road nearest its target and cannot drive further
			-- (indoors, off the road, a yard, or the waypoint's own road): they
			-- get out here and walk the rest. A waypoint's road may be a long
			-- walk away, so it allows the full walking distance.
			local short_m = if u.distraction == true then STUCK_WALK_M else 110.0
			if same_level and flat <= short_m and stopped and u.go_x ~= nil and u.go_y ~= nil
				and dist(cx, cy, u.go_x, u.go_y) <= 10.0 and u.role ~= "tank" and u.role ~= "air" then
				-- Assault waypoint: the car reached the road node nearest the
				-- marker and the marker is still a short walk/drive away. Try
				-- the short final straight leg to it once before getting out;
				-- from a road farther than that, park and walk instead.
				if u.distraction == true and OPT.assault ~= false and flat > 25.0 and flat <= 45.0
					and u.drive.node ~= true then
					u.drive.node = true
					M.drive_to(u, ax, ay, az)
					u.drive.at_x, u.drive.at_y, u.drive.at = cx, cy, C.time.now
				else
					M.bail_out(u, ped, ax, ay, az, flat, "stopped short")
					return
				end
			end
			if u.go_x ~= nil and u.go_y ~= nil and dist(cx, cy, u.go_x, u.go_y) <= 25.0
				and dist(cx, cy, ax, ay) > 55.0 then
				M.drive_to(u, ax, ay, az) -- the next leg toward you
				u.drive.at_x, u.drive.at_y, u.drive.at = cx, cy, C.time.now
			end
			if u.polls % 4 == 0 and dist(u.aim_x, u.aim_y, ax, ay) > 20 then
				M.drive_to(u, ax, ay, az) -- you moved: the new place
				u.drive.at_x, u.drive.at_y, u.drive.at = cx, cy, C.time.now
			end
			-- A car that hasn't moved (traffic, a fence, a bad turn): the driver is sent on again.
			if u.drive.at == 0.0 then
				u.drive.at_x, u.drive.at_y, u.drive.at = cx, cy, C.time.now
			elseif C.time.now - u.drive.at >= STUCK_S then
				local moved = dist(cx, cy, u.drive.at_x, u.drive.at_y)
				-- Below STUCK_M, or wedged against something (a gate, a fence) with
				-- the engine pushing but barely any ground covered.
				if moved < STUCK_M or (moved < 8.0 and type(speed) == "number" and speed <= 1.0) then
					-- A waypoint car that stalls far out is not "blocked" - it took a
					-- wrong street or rammed a wall. It used to be written off there
					-- and the crew fought wherever it stopped ("blocked 169 m" in the
					-- log); putting the car back on a street 40-90 m from the marker
					-- and letting it drive in again is what keeps the assault at the
					-- waypoint instead of in a random car park.
					local far_wp = u.distraction == true and OPT.assault ~= false and flat > 60.0
					if u.drive.repos ~= true and u.role ~= "tank" and u.role ~= "air"
						and (not (u.distraction == true and OPT.assault ~= false) or far_wp) then
						u.drive.repos = true
						if M.reposition(u, ax, ay, az) then
							u.drive.stalls = 0
							u.drive.at_x, u.drive.at_y, u.drive.at = 0.0, 0.0, 0.0
							log(string.format("%s unit (%s): stuck %.0f m from the scene, moved to another street once",
								svc.key, u.who or "", flat))
							return
						end
					end
					u.drive.stalls += 1
					local quick = u.role == "backup" or u.role == "swat" or u.role == "noose"
					local assault_wp = u.distraction == true and OPT.assault ~= false
					-- The car stalled on the navmesh drive (drive_to): send it on
					-- with the road legs once before giving up on it - one task
					-- type, then the other.
					if u.drive.stalls == 1 and u.drive.fell_back ~= true then
						u.drive.fell_back = true
						if u.drive.mode == "nav" then M.navmesh_failed() end
						log(string.format("%s unit (%s): the navmesh drive is not getting there, back to road legs",
							svc.key, u.who or ""))
						M.drive_to(u, ax, ay, az)
						u.drive.at_x, u.drive.at_y, u.drive.at = cx, cy, C.time.now
						return
					end
					local bail_n = if quick or assault_wp then 1 else 3
					-- A waypoint's road may be a long walk away; a normal call
					-- keeps the 7f8ec85 walk limit (160 m).
					local bail_m = if u.distraction == true then STUCK_WALK_M else 160.0
					-- Getting out is only worth it near the marker: from 160 m out the
					-- crew walked into a fight in the wrong place. A waypoint car this
					-- far keeps driving (and is repositioned above) instead, until the
					-- 3-minute timeout ends the unit.
					local near_enough = u.distraction ~= true or flat <= 60.0
					if u.drive.stalls >= bail_n and u.role ~= "tank" and u.role ~= "air" and near_enough then
						-- Close to a fixed waypoint, get out and walk even when the
						-- car sits at another height (a ramp/overpass beside the
						-- marker): the crew's own navigation reaches the marker,
						-- while finishing the unit never gets anyone there.
						if (same_level or (u.distraction == true and flat <= 60.0)) and flat <= bail_m then
							-- Blocked by a gate, fence or jam: get out and walk the rest.
							M.bail_out(u, ped, ax, ay, az, flat, "blocked")
							return
						elseif u.distraction == true then
							-- A fixed waypoint cannot move: sending the car on again
							-- would only race the engine for another 3 minutes.
							M.finish(u, string.format("the waypoint is out of reach (car stuck %.0f m away, height %s vs site %.0f)",
								flat, if type(cz) == "number" then string.format("%.0f", cz) else "?", az))
							return
						elseif not same_level then
							-- The car is on another level (an overpass or in a tunnel)
							-- and cannot get down to you: getting out up there would
							-- only leave the crew stranded above the scene.
							M.finish(u, string.format("the car could not reach your level (stuck %.0f m away)", flat))
							return
						end
					end
					log(string.format("%s unit (%s): the car is stuck %.0f m from the scene, sent on again", svc.key, u.who or "", flat))
					M.drive_to(u, ax, ay, az)
				else
					u.drive.stalls = 0
				end
				u.drive.at_x, u.drive.at_y, u.drive.at = cx, cy, C.time.now
			end
			if u.polls > 360 then
				M.finish(u, if u.distraction then "did not reach the waypoint in 3 minutes" else "did not reach you in 3 minutes")
			end
		end
	elseif u.phase == "out" then
		k9_tick(u)
		-- A wiped crew is a finished unit. Without this it sat on the phone
		-- panel showing its last status ("backup called") until the quiet
		-- timer ran out - up to a minute of a unit that no longer existed.
		-- keep = true hands the car and the bodies back to the game instead of
		-- deleting them: they stay on the street and the game's own cleanup
		-- takes them, and a released entity no longer counts as a mission one.
		local any_alive = false
		for _, p in u.crew do
			if alive(p) then any_alive = true; break end
		end
		if not any_alive then
			M.finish(u, "the crew is gone", true)
			return
		end
		local busy = scene_poll(u, ped, ax, ay, az)
		if not busy and u.role ~= "air" and u.role ~= "tank" and (u.polls == 4 or u.polls % 10 == 0) then
			for i, p in u.crew do
				if valid(p) then
					if u.distraction then
						-- Distraction crews stay at the waypoint and walk back to
						-- their car when it is quiet, never following the player.
						if valid(u.car) then
							call("TASK::TASK_GO_TO_ENTITY", "h,h,i32,f32,f32->", p, u.car, -1, 2.5 + i, 1.0)
						end
					else
						call("TASK::TASK_GO_TO_ENTITY", "h,h,i32,f32,f32->", p, ped, -1, 2.5 + i, 1.0)
					end
				end
			end
		end
		local cx, cy = nil, nil
		if u.walked == true then
			-- Crew on foot after leaving a blocked car: their own place counts,
			-- not the car parked far back.
			for _, p in u.crew do
				if valid(p) then
					cx, cy = position(p)
					if cx ~= nil then break end
				end
			end
		elseif valid(u.car) then
			cx, cy = position(u.car :: string)
		end
		-- A crew on foot after leaving a blocked car is still on its way in;
		-- a distraction crew that got out up to WALK_M from the waypoint must
		-- not count as having left it the moment the car stops there. A normal
		-- call allows the walk limit it bailed out within (160 m).
		local away_m = if u.walked == true then (if u.distraction then STUCK_WALK_M else 160.0) + 10.0
			else if u.distraction then WALK_M + 10.0 else AWAY_M
		-- Chasing a fleeing suspect in the car takes the crew away from the
		-- scene anchor on purpose: do not call that "left the scene" while the
		-- chase is on (nor for 30 s after catching up, so they can search there).
		local chasing = u.pursuit ~= nil or (u.pursuit_hold ~= nil and C.time.now < u.pursuit_hold)
		local far = not chasing and cx ~= nil and cy ~= nil and dist(cx, cy, ax, ay) > away_m
		local sc = u.scene
		local quiet_for = if sc.acted then QUIET_AFTER_S else NOTHING_S
		local done = not busy and C.time.now - sc.quiet_since >= quiet_for
		-- Don't call time out while the unit is still fighting or clearing suspects.
		local timed_out = C.time.now - u.since >= MAX_SCENE_S and not busy
		if done or timed_out or far then
			log(string.format("%s unit: %s", svc.key, if far then (if u.distraction then "left the waypoint" else "you left") elseif done then
				(if sc.acted then "all clear" else "nothing going on") else "time is up"))
			if done and not sc.acted and svc.key == "ems" then
				-- Why: who was by you and how hurt (the game's longest near list so far).
				local seen, worst, share = 0, "", 2.0
				for _, p in people_near(px, py, pz, FIRE_M, ped) do
					seen += 1
					local ph, pm = health(p)
					if ph ~= nil and pm ~= nil and ph / pm < share then
						share, worst = ph / pm, string.format("%d of %d", ph, pm)
					end
				end
				log(string.format("ems unit: %d people within %.0f m, the most hurt %s; longest near list %d",
					seen, FIRE_M, if worst == "" then "none" else worst, COUNT.near_max))
			end
			-- Mutual support: this scene is cleared but another one is still in a
			-- fight. A police crew whose car is close enough gets back in and
			-- drives over to join that scene as a backup unit instead of leaving.
			-- The other scene keeps its own lead, heat and calls; this crew just
			-- fights there (and shows under that scene in the panel).
			if svc.key == "police" and done and u.role ~= "air" and u.role ~= "tank" and u.role ~= "boat" and u.boat ~= true and valid(u.car) then
				local ccx, ccy = position(u.car :: string)
				local crew_near = false
				for _, p in u.crew do
					if valid(p) and ccx ~= nil and ccy ~= nil then
						local ox, oy = position(p)
						if ox ~= nil and oy ~= nil and dist(ox, oy, ccx :: number, ccy :: number) <= 90.0 then
							crew_near = true
							break
						end
					end
				end
				local tinc, tn, td = nil, 0, 0.0
				if crew_near then tinc, tn, td = support_target(u, ax, ay) end
				if tinc ~= nil then
					local old_inc = u.incident
					M.scene_end(u, ped)
					if old_inc ~= nil and old_inc.lead == u then old_inc.lead = nil end
					u.lead = false
					if u.role == nil or u.role == "earlier" then u.role = "backup" end
					u.incident = tinc
					u.site = tinc.site
					u.distraction = tinc.distraction == true
					u.walked = false
					u.go_x, u.go_y = nil, nil
					M.drive_reset(u)
					u.aim_x, u.aim_y = nil, nil
					-- The new scene is not a chase: a leftover pursuit or its
					-- 30 s hold would exempt this crew from the far/left check
					-- right after arriving.
					u.pursuit, u.pursuit_hold = nil, nil
					-- Fresh drive leg: relay/log state from the old one does not carry.
					u.straight_logged = nil
					u.scene = nil
					u.doing = "helping at another scene"
					if valid(u.car) then call("VEHICLE::SET_VEHICLE_HANDBRAKE", "h,b->", u.car, false) end
					for i, p in u.crew do
						if valid(p) and valid(u.car) then
							call("TASK::TASK_ENTER_VEHICLE", "h,h,i32,i32,f32,i32->", p, u.car, 20000, svc.seats[i], 1.0, 0)
						end
					end
					u.phase, u.polls = "redeploy", 0
					log(string.format("police unit: %s cleared - going over to help at the other scene (%d threats, %.0f m away)",
						u.who or "crew", tn, td))
					return
				end
			end
			u.doing = if done and not sc.acted then "all quiet" else "all clear"
			if u.role == "air" then
				-- Give it somewhere to go first, then hand it to the game: a
				-- deleted helicopter disappears in mid-air over the player.
				P.air_leave(u)
				M.finish(u, "flying off", true)
				return
			end
			M.scene_end(u, ped)
			if svc.key == "ems" then F.ems_done(u) end
			if valid(u.car) then call("VEHICLE::SET_VEHICLE_HANDBRAKE", "h,b->", u.car, false) end
			for i, p in u.crew do
				if svc.key == "fire" and valid(p) then call("TASK::CLEAR_PED_TASKS", "h,b->", p, false) end -- the hose down
				if valid(p) and valid(u.car) and u.role ~= "tank" then
					call("TASK::TASK_ENTER_VEHICLE", "h,h,i32,i32,f32,i32->", p, u.car, 20000, svc.seats[i], 1.0, 0)
				end
			end
			u.phase, u.polls = "leave", 0
			log(svc.key .. " unit: leaving")
		end
	elseif u.phase == "leave" then
		local driver, car = u.crew[1], u.car
		if not valid(driver) or not valid(car) then M.finish(u, "gone"); return end
		local ok, seated = call("PED::IS_PED_SITTING_IN_VEHICLE", "h,h->b", driver, car)
		if (ok and seated == true) or u.polls > 50 then
			if u.role == "boat" or u.boat == true then
				M.finish(u, "sailing off")
				return
			end
			M.lights(car :: string, false, false)
			call("TASK::TASK_VEHICLE_DRIVE_WANDER", "h,h,f32,u32,b->", driver, car, 14.0, WANDER_FLAGS, false)
			-- Released, not deleted: the wander task was just given and the car
			-- drives off as ambient traffic instead of vanishing on the spot.
			M.finish(u, "driving off", true)
		end
	elseif u.phase == "redeploy" then
		-- Back in the car after its own scene cleared: drive to the other scene
		-- it is going to help at (its anchor is the new incident's site, or you).
		local driver, car = u.crew[1], u.car
		if not valid(driver) or not valid(car) then M.finish(u, "gone"); return end
		local ok, seated = call("PED::IS_PED_SITTING_IN_VEHICLE", "h,h->b", driver, car)
		if (ok and seated == true) or u.polls > 60 then
			M.drive_to(u, ax, ay, az)
			u.phase, u.polls, u.since = "drive", 0, C.time.now
			u.doing = "helping at another scene"
		end
	end
end

local poll_left = 0.0
-- The unit list is polled a quarter at a time on the 0.125 s ticks below: all
-- of them on the same tick was where the 30-50 ms spike came from.
local poll_units: { Unit } = {}
local poll_slot_left = 0.0
local poll_slot = 0
local start_cleared, last_assault_at = false, -99.0
-- Per-officer stray-bullet tolerance: a single light hit is only recorded;
-- two hits, 20+ damage or a downed officer counts as an attack.
local officer_hp_seen: { [string]: number } = {}
local officer_hits_at: { [string]: number } = {}
local officer_hits: { [string]: number } = {}
-- Calm-down watchdog for the game's own police (not the Shrike crews): while
-- the player has no wanted level and has not attacked anyone recently, nearby
-- game cops that are still fighting the player are pulled off and their alert
-- meter is reset. The police-ignore flag is only held while a game cop is
-- actually fighting the player (or was pulled off moments ago): left on all the
-- time it makes the law system ignore the player and drop wanted levels. Without
-- this the engine's cop AI occasionally keeps a grudge (a filled alert meter or
-- an old combat task) after the stars are gone.
local police_ignoring = false
local calm_cops: { [string]: number } = {}
local calm_log_at, calm_pull_log_at = -99.0, -99.0

-- John Wick CQB (BETA): escape countdown while the player is out of the
-- cordon, and the native-police spawn filter that keeps game-hook police
-- spawns out of the nearby vehicle pool while a Shrike police scene runs.
local cqb_evade_at: number? = nil
local jw_call_at = -99.0
local jw_cop_log_at = -99.0
local jw_veh_sweep_at = -99.0
local spawn_stats_seen, spawn_stats_blocked = 0, 0
local spawn_log_at = -99.0
local spawn_filters: { any } = {}
local spawn_seen_models: { [string]: boolean } = {}
local spawn_seen_list: { string } = {}
local spawn_seen_logged = 0

local function native_police_filter(req: any): string?
	if OPT.john_wick ~= true or req == nil then return nil end
	-- Shrike's own VISE::_CREATE_* spawns have source "vise_native" and pass;
	-- everything else that spawns a police model while a Shrike police scene
	-- runs is blocked (native dispatch spawns arrive as source "game_hook").
	if req.source == "vise_native" then return nil end
	local raw = tostring(req.original_model or req.model or "")
	-- Diagnostic: keep the first few non-Shrike spawn models of the session
	-- so the log shows what the game actually spawns (kind:model).
	if #spawn_seen_list < 12 then
		local key = string.format("%s:%s", tostring(req.kind or "?"), string.upper(raw))
		if not spawn_seen_models[key] then
			spawn_seen_models[key] = true
			table.insert(spawn_seen_list, key)
		end
	end
	local num = tonumber(raw)
	local known = num ~= nil and M.police_models[num] == true
	if not known then known = M.police_models[string.upper(raw)] == true end
	if not known then return nil end
	local active = false
	for _, u in pairs(units) do
		if u.svc.key == "police" and u.phase ~= "gone" and u.phase ~= "leave" then
			active = true
			break
		end
	end
	if not active then return nil end
	return "block"
end

if type(vise.spawn) == "table" and type(vise.spawn.available) == "function" then
	local ok_av, av = pcall(vise.spawn.available)
	if ok_av and av == true then
		pcall(vise.spawn.clear)
		local okv, tv = pcall(vise.spawn.on_vehicle, native_police_filter, 0)
		if okv and tv ~= nil and tv ~= false then table.insert(spawn_filters, tv) end
		local okp, tp = pcall(vise.spawn.on_ped, native_police_filter, 0)
		if okp and tp ~= nil and tp ~= false then table.insert(spawn_filters, tp) end
		log(string.format("john wick mode: native police spawn filters ready (%d)", #spawn_filters))
	end
end

local wanted_retry: { ped: string, lvl: number, at: number, tries: number }? = nil

-- Raise the player's wanted level with the game's police actually responding:
-- the calm watchdog's ignore flag (and event blocking on pulled cops) must be
-- off first, otherwise the law system drops the incident and no cop comes.
local function raise_wanted(ped: string, lvl: number)
	if police_ignoring then
		police_ignoring = false
		call("PLAYER::SET_POLICE_IGNORE_PLAYER", "h,b->", ped, false)
	end
	for p, _at in calm_cops do
		if alive(p) then call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", p, false) end
	end
	table.clear(calm_cops)
	call("LAW::_SET_WANTED_SUPPRESSED", "b->", false)
	call("PLAYER::SET_PLAYER_WANTED_LEVEL", "h,i32->", ped, lvl)
	-- VISE 1.0.0 law introspection reads CPedECS_C4A directly. In game the
	-- first read right after the set came back 0 and the stars never stuck
	-- (the calm guard then pulled the game's cops off again): confirm on the
	-- next polls and re-apply a few times before reporting a failure.
	wanted_retry = { ped = ped, lvl = lvl, at = C.time.now + 0.6, tries = 0 }
end

vise.on_tick(function(dt: number)
	C.time.now += if type(dt) == "number" and dt > 0 and dt < 1 then dt else 0.016
	U.app_tick()
	U.contact_tick()
	U.call_tick()
	U.tow_contact_tick()
	local t_doors = C.perf_now()
	Doors.tick()
	C.perf("doors", t_doors)
	poll_left -= dt
	if poll_left <= 0 then
		poll_left = 0.5
		local ped = me()
		if ped ~= nil then
			if not start_cleared then
				start_cleared = true
				-- A previous copy (hot reload) may have left the wanted guard on:
				-- start clean so the game's own wanted system is not blocked.
				call("PLAYER::SET_POLICE_IGNORE_PLAYER", "h,b->", ped, false)
				call("LAW::_SET_WANTED_SUPPRESSED", "b->", false)
			end
			if C.ped_type == nil then find_ped_type(ped) end
			if wanted_retry ~= nil and C.time.now >= wanted_retry.at then
				local real = law_state(wanted_retry.ped)
				if real >= wanted_retry.lvl then
					wanted_retry = nil
				elseif wanted_retry.tries >= 3 then
					log(string.format("wanted: the game did not take %d stars after %d tries (law reads %d)",
						wanted_retry.lvl, wanted_retry.tries + 1, real))
					wanted_retry = nil
				else
					wanted_retry.tries += 1
					wanted_retry.at = C.time.now + 0.6
					call("LAW::_SET_WANTED_SUPPRESSED", "b->", false)
					call("PLAYER::SET_PLAYER_WANTED_LEVEL", "h,i32->", wanted_retry.ped, wanted_retry.lvl)
				end
			end
			-- John Wick CQB escape: once the player is more than 140 m from every
			-- live officer of the cordon and no officer can see them, the director
			-- stops sending waves and a 20 s evade countdown starts; when it runs
			-- out the wanted level is cleared and the units withdraw. Coming back
			-- into sight or range cancels the countdown.
			if OPT.john_wick == true then
				-- John Wick wanted takeover: the game's own dispatch is blocked in
				-- this mode, so wanted stars without a 911 call get a Shrike
				-- police scene on the player instead: the crew is told the player
				-- is the assailant and the director scales SWAT/NOOSE to the stars.
				local wl_jw = wanted_state(ped)
				local player_police = false
				for _, u in pairs(units) do
					if u.svc.key == "police" and u.phase ~= "gone" and u.phase ~= "leave"
						and u.incident ~= nil and u.incident.site == nil then
						player_police = true
						if wl_jw > 0 and u.scene ~= nil and u.scene.player_assault ~= true then
							u.scene.player_assault = true
							u.scene.player_attacked_at = C.time.now
							if u.lead ~= false and u.role ~= "air" and u.role ~= "tank" then
								log(string.format("john wick mode: wanted %d - the crew turns on the player", wl_jw))
							end
						end
					end
				end
				if wl_jw > 0 and not player_police and C.time.now - jw_call_at >= 8.0 then
					jw_call_at = C.time.now
					local okj, whyj, _, uj = M.call_police()
					if okj and uj ~= nil then
						log(string.format("john wick mode: wanted %d with no unit out - police dispatched on the player", wl_jw))
					else
						log("john wick mode: wanted takeover call refused: " .. tostring(whyj))
					end
				end
				local ex, ey = position(ped)
				if ex ~= nil and ey ~= nil then
					local near_units: { Unit } = {}
					local nearest = math.huge
					for _, u in pairs(units) do
						if u.svc.key == "police" and u.phase ~= "gone" and u.phase ~= "leave" then
							local crew_near = false
							for _, o in u.crew do
								if alive(o) then
									local ox, oy = position(o)
									if ox ~= nil and oy ~= nil then
										local d = dist(ex, ey, ox, oy)
										if d < nearest then nearest = d end
										if d <= 600.0 then crew_near = true end
									end
								end
							end
							if crew_near then table.insert(near_units, u) end
						end
					end
					local seen = false
					if nearest > 140.0 then
						for _, u in near_units do
							for _, o in u.crew do
								if alive(o) then
									local ok_l, los = call("ENTITY::HAS_ENTITY_CLEAR_LOS_TO_ENTITY", "h,h,b,b->b", o, ped, true, false)
									if ok_l and los == true then seen = true; break end
								end
							end
							if seen then break end
						end
					end
					local evading = #near_units > 0 and nearest > 140.0 and not seen
					if evading then
						if cqb_evade_at == nil then
							cqb_evade_at = C.time.now
							log("john wick mode: out of the cordon - 20 s to lose them")
						end
						for _, u in near_units do
							if u.incident ~= nil then u.incident.evading = true end
						end
						local left = 20.0 - (C.time.now - cqb_evade_at)
						if left <= 0.0 then
							cqb_evade_at = nil
							wanted_retry = nil
							call("PLAYER::SET_PLAYER_WANTED_LEVEL", "h,i32->", ped, 0)
							local gone = 0
							for _, u in pairs(units) do
								if u.svc.key == "police" and u.phase ~= "gone" and u.phase ~= "leave" then
									M.finish(u, "the suspect got away")
									gone += 1
								end
							end
							for _, inc in C.incidents do inc.evading = false end
							C.cqb_evade = nil
							log(string.format("john wick mode: the suspect got away - wanted cleared, %d unit(s) withdrawn", gone))
						else
							C.cqb_evade = { left = left, at = cqb_evade_at }
						end
					else
						if cqb_evade_at ~= nil then
							cqb_evade_at = nil
							log("john wick mode: back in contact - evade cancelled")
						end
						C.cqb_evade = nil
						for _, inc in C.incidents do
							if inc.evading == true then inc.evading = false end
						end
					end
				end
			elseif cqb_evade_at ~= nil or C.cqb_evade ~= nil then
				cqb_evade_at = nil
				C.cqb_evade = nil
				for _, inc in C.incidents do inc.evading = false end
			end
			if OPT.john_wick == true and type(vise.spawn) == "table" and type(vise.spawn.stats) == "function"
				and C.time.now - spawn_log_at >= 5.0 then
				local ok_s, st = pcall(vise.spawn.stats)
				if ok_s and type(st) == "table" then
					local vs, vb = tonumber(st.vehicle_seen) or 0, tonumber(st.vehicle_blocked) or 0
					local ps, pb = tonumber(st.ped_seen) or 0, tonumber(st.ped_blocked) or 0
					if vs + ps ~= spawn_stats_seen or vb + pb ~= spawn_stats_blocked then
						spawn_stats_seen, spawn_stats_blocked = vs + ps, vb + pb
						spawn_log_at = C.time.now
						log(string.format("john wick mode: spawn filter stats - vehicle %d seen/%d blocked, ped %d seen/%d blocked",
							vs, vb, ps, pb))
					end
				end
			end
			if OPT.john_wick == true and spawn_seen_logged < #spawn_seen_list then
				for i = spawn_seen_logged + 1, #spawn_seen_list do
					log("john wick mode: game spawn seen " .. spawn_seen_list[i])
				end
				spawn_seen_logged = #spawn_seen_list
			end
			if OPT.tow then T.watch_your_car(ped) end
			-- Snapshots: unit_poll can add a unit (backup, SWAT) or finish one.
			-- Every unit has its own key now, so any finished unit is dropped.
			local active: { Unit } = {}
			local drop: { string } = {}
			for key, u in units do
				if u.phase ~= "gone" then
					table.insert(active, u)
				else
					C.remember_finished(key, u)
					table.insert(drop, key)
				end
			end
			for _, key in drop do units[key] = nil end
			-- Handed to the 0.125 s slot loop at the end of this handler.
			poll_units = active
			-- Drop assault tracking for officers whose unit has finished so the
			-- per-handle tables do not grow over a long session.
			-- Every Shrike crew member and vehicle, of every service: the John Wick
			-- native-police cleanup must never touch a unit Shrike itself spawned.
			local live_officers: { [string]: boolean } = {}
			local shrike_cars: { [string]: boolean } = {}
			for _, u in active do
				if u.phase ~= "gone" then
					for _, o in u.crew do
						if o ~= nil and valid(o) then live_officers[o :: string] = true end
					end
					if type(u.car) == "string" and valid(u.car) then shrike_cars[u.car] = true end
				end
			end
			for h in pairs(officer_hp_seen) do
				if not live_officers[h] then officer_hp_seen[h] = nil end
			end
			for h in pairs(officer_hits_at) do
				if not live_officers[h] then officer_hits_at[h] = nil end
			end
			for h in pairs(officer_hits) do
				if not live_officers[h] then officer_hits[h] = nil end
			end
			-- Calm-down watchdog for the game's own police.
			do
				local now_c = C.time.now
				-- Real wanted state via VISE 1.0.0 law introspection: the native
				-- wanted read can say 0 while the incident is suppressed.
				local wanted_c, pursuers_c = wanted_state(ped)
				local bx, by, bz = position(ped)
				local game_cops: { string } = {}
				if bx ~= nil and by ~= nil and bz ~= nil then
					local cop_r = if OPT.john_wick == true then 100.0 else 60.0
					for _, p in C.people_near(bx, by, bz, cop_r, ped) do
						if alive(p) and not live_officers[p] then
							local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
							if cop == true then game_cops[#game_cops + 1] = p end
						end
					end
				end
				-- The player hit a game cop: same rule as the crews (2 stars, the
				-- calm window ends), so the ignore flag cannot be used as cover.
				local hit_cop = false
				for _, p in game_cops do
					local okh, hit = call("ENTITY::HAS_ENTITY_BEEN_DAMAGED_BY_ENTITY", "h,h,b,b->b", p, ped, false, false)
					if okh and hit == true then
						call("ENTITY::CLEAR_ENTITY_LAST_DAMAGE_ENTITY", "h->", p)
						hit_cop = true
					end
				end
				if hit_cop then
					last_assault_at = now_c
					if OPT.wanted_punish and wanted_c < 2 then
						raise_wanted(ped, 2)
						wanted_c = 2
						log("player attacked a game police officer: wanted level 2")
					end
				end
				-- John Wick mode: the game's own dispatch spawns do not go through
				-- the vise.spawn hooks (the log shows no non-vise spawn requests),
				-- so native officers that do appear near the wanted player are
				-- removed outright, together with their car (unless it is a
				-- Shrike unit's own vehicle or has Shrike crew inside). Shrike's
				-- own spawns use VISE::_CREATE_* and are excluded by handle.
				if OPT.john_wick == true and wanted_c > 0 then
					local removed, cars_removed = 0, 0
					for _, p in game_cops do
						if alive(p) then
							local okv, veh = call("PED::GET_VEHICLE_PED_IS_USING", "h,b->h", p, false)
							M.free_script_entity(p)
							removed += 1
							if okv and type(veh) == "string" and valid(veh) and shrike_cars[veh] ~= true then
								local ours_in = false
								for h in pairs(live_officers) do
									local okv2, v2 = call("PED::GET_VEHICLE_PED_IS_USING", "h,b->h", h, false)
									if okv2 and v2 == veh then ours_in = true; break end
								end
								if not ours_in then
									M.free_script_entity(veh)
									cars_removed += 1
								end
							end
						end
					end
					-- Empty native police cars left behind (the dispatch car spawns
					-- before its officers): sweep nearby vehicles by model, never a
					-- Shrike vehicle.
					if bx ~= nil and by ~= nil and bz ~= nil and now_c - jw_veh_sweep_at >= 1.0 then
						jw_veh_sweep_at = now_c
						for vh, model in C.near(C.VEHICLES, bx, by, bz, 100.0) do
							if shrike_cars[vh] ~= true then
								local num = tonumber(model)
								local cop_car = (num ~= nil and M.police_models[num] == true)
									or M.police_models[string.upper(model)] == true
								if cop_car then
									M.free_script_entity(vh)
									cars_removed += 1
								end
							end
						end
					end
					if removed > 0 or cars_removed > 0 then
						local log_gap = if removed > 0 then 15.0 else 30.0
						if now_c - jw_cop_log_at >= log_gap then
							jw_cop_log_at = now_c
							log(string.format("john wick mode: removed %d native police officer(s) and %d vehicle(s) near the player",
								removed, cars_removed))
						end
						if removed > 0 then
							local still: { string } = {}
							for _, p in game_cops do
								if alive(p) then still[#still + 1] = p end
							end
							game_cops = still
						end
					end
				end
				-- A waypoint assault in progress is ours: the game's own cops in the
				-- area are fighting the crowd through the hate group, and this guard
				-- used to clear their tasks, zero their alertness and park them on a
				-- 30 s event block for being "in combat with the player" - while
				-- the player was standing in the gunfight he had called in. The
				-- guard stands down while a waypoint crew is on foot here, and any
				-- cop it already parked is released at once.
				local wp_fight = false
				for _, v in C.units_in(nil, "police") do
					if v.distraction == true and v.phase == "out" then wp_fight = true; break end
				end
				if wp_fight then
					for p, at in pairs(calm_cops) do
						if alive(p) then call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", p, false) end
						if now_c - at > 30.0 then calm_cops[p] = nil end
					end
					-- The guard stands down as a whole, but a cop beating on the
					-- player while the crews fight the crowd is still pulled: his
					-- task is dropped and he goes back to the hate group. No
					-- ignore flag, no alertness zeroing, no event block - those
					-- were what disarmed the fight.
					local wp_pulled = 0
					for _, p in game_cops do
						if alive(p) and (calm_cops[p] or 0.0) + 2.0 <= now_c then
							local _, c = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, ped)
							local _, c2 = call("PED::IS_PED_IN_COMBAT", "h,h->b", ped, p)
							if c == true or c2 == true then
								calm_cops[p] = now_c
								call("TASK::CLEAR_PED_TASKS", "h,b->", p, false)
								wp_pulled += 1
							end
						end
					end
					if wp_pulled > 0 and now_c - calm_pull_log_at >= 5.0 then
						calm_pull_log_at = now_c
						log(string.format("wanted guard: pulled %d game police officer(s) off the player (waypoint assault)", wp_pulled))
					end
				end
				local calm = (not wp_fight) and wanted_c == 0 and pursuers_c == 0 and now_c - last_assault_at >= 3.0
				if calm then
					local pulled = 0
					local fighting = false
					for _, p in game_cops do
						call("PED::SET_PED_ALERTNESS", "h,i32->", p, 0)
						local _, c = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, ped)
						local _, c2 = call("PED::IS_PED_IN_COMBAT", "h,h->b", ped, p)
						if c == true or c2 == true then
							fighting = true
							call("TASK::CLEAR_PED_TASKS", "h,b->", p, false)
							call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", p, true)
							calm_cops[p] = now_c
							pulled += 1
						end
					end
					-- The ignore flag is only held while a game cop is actually
					-- fighting the player (or was pulled off moments ago). Left on
					-- all the time, the law system ignores the player and drops
					-- every wanted level (and new crimes never get a response).
					local hold = fighting
					if not hold then
						for p, at in calm_cops do
							if now_c - at <= 6.0 and alive(p) then hold = true; break end
						end
					end
					if hold then
						if not police_ignoring then
							police_ignoring = true
							call("PLAYER::SET_POLICE_IGNORE_PLAYER", "h,b->", ped, true)
							if now_c - calm_log_at >= 10.0 then
								calm_log_at = now_c
								log("wanted guard: pulled the game's police off the player (no wanted level)")
							end
						end
					elseif police_ignoring then
						police_ignoring = false
						call("PLAYER::SET_POLICE_IGNORE_PLAYER", "h,b->", ped, false)
					end
					if pulled > 0 and now_c - calm_pull_log_at >= 5.0 then
						calm_pull_log_at = now_c
						log(string.format("wanted guard: pulled %d game police officer(s) off the player (no wanted level)", pulled))
					end
					for p, at in calm_cops do
						if now_c - at > 30.0 or not alive(p) then
							if alive(p) then call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", p, false) end
							calm_cops[p] = nil
						end
					end
				else
					if police_ignoring then
						police_ignoring = false
						call("PLAYER::SET_POLICE_IGNORE_PLAYER", "h,b->", ped, false)
					end
					for p, _at in calm_cops do
						if alive(p) then call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", p, false) end
					end
					table.clear(calm_cops)
				end
			end
			P.lead_tick()
			C.prune_incidents()
			D.fit_looks()
			if not U.is_calling() then
				local bx, by, bz = position(ped)
				if bx ~= nil and by ~= nil and bz ~= nil then P.bystander_tick(ped, bx, by, bz) end
			end
			-- Never suppress the game's wanted system: if the player keeps
			-- causing trouble, the game's own stars and police response apply.
			-- Assaulting the officers called through 911 is still punished, with
			-- tolerance for one stray hit: a vehicle bump is a 1-star warning;
			-- on foot, 20+ damage, a downed officer or 2 hits on the same
			-- officer within 4 s is a 2-star attack. A lone minor graze during
			-- a firefight does not instantly put the player on 2 stars.
			local _, in_veh = call("PED::IS_PED_IN_ANY_VEHICLE", "h,b,b,b->b", ped, false, true, false)
			local my_veh = nil
			if in_veh == true then
				local okv, v = call("PED::GET_VEHICLE_PED_IS_USING", "h,b->h", ped, false)
				if okv and valid(v) then my_veh = v end
			end
			local _, shooting = call("PED::IS_PED_SHOOTING", "h->b", ped)
			local now = C.time.now
			for _, u in active do
				local is_police = u.svc.key == "police"
				-- Medics and firefighters are protected too: hurting or killing
				-- them is a major offence (2 stars for a hit, 3 for a downed
				-- one) and turns the responding officers of that scene on you.
				local is_medic = u.svc.key == "ems" or u.svc.key == "fire"
				if is_police or is_medic then
					for _, o in u.crew do
						if o ~= nil and valid(o) then
							local ok, hit = call("ENTITY::HAS_ENTITY_BEEN_DAMAGED_BY_ENTITY", "h,h,b,b->b", o, ped, false, false)
							local by_car = false
							if not (ok and hit == true) and my_veh ~= nil then
								local okc, vh = call("ENTITY::HAS_ENTITY_BEEN_DAMAGED_BY_ENTITY", "h,h,b,b->b", o, my_veh, false, false)
								by_car = okc and vh == true
							end
							local hs = o :: string
							local _, hnow = call("ENTITY::GET_ENTITY_HEALTH", "h->i32", hs)
							local hprev = officer_hp_seen[hs]
							local dmg = if type(hprev) == "number" and type(hnow) == "number"
								then math.max(0.0, hprev - hnow) else 0.0
							officer_hp_seen[hs] = if type(hnow) == "number" then hnow else hprev
							if (ok and hit == true) or by_car then
								call("ENTITY::CLEAR_ENTITY_LAST_DAMAGE_ENTITY", "h->", o)
								-- Say it out loud once per hit: the next log then
								-- shows whether the hit was seen at all, and which
								-- branch it took, without guessing from the stars.
								C.log_every("officer_hit", 2.0, string.format(
									"wanted: the player hit a %s crew officer (dmg %.0f, wanted %d, punish %s)",
									u.svc.key, dmg, wanted_state(ped), tostring(OPT.wanted_punish)))
								if is_medic then
									if OPT.wanted_punish and now - last_assault_at >= 2.0 then
										last_assault_at = now
										local cur = wanted_state(ped)
										local lvl = math.max(cur, if not alive(o) or dmg >= 20.0 then 3 else 2)
										if lvl > cur then
											raise_wanted(ped, lvl)
											log(string.format("player attacked the medics/firefighters: wanted level %d", lvl))
										end
									end
									for _, v in active do
										if v.svc.key == "police" and v.incident == u.incident and v.scene ~= nil then
											v.scene.player_assault = true
											v.scene.player_attacked_at = now
										end
									end
								elseif by_car or (in_veh == true and shooting ~= true) then
									officer_hits[hs] = 0
									if OPT.wanted_punish and now - last_assault_at >= 2.0 then
										last_assault_at = now
										local cur = wanted_state(ped)
										local lvl = math.max(cur, 1)
										if lvl > cur then raise_wanted(ped, lvl) end
										log(string.format("player hit the responding officers: wanted level %d (warning)", lvl))
									end
								else
									if now - (officer_hits_at[hs] or -99.0) > 4.0 then officer_hits[hs] = 0 end
									officer_hits_at[hs] = now
									officer_hits[hs] = (officer_hits[hs] or 0) + 1
									local hits = officer_hits[hs] or 0
									local heavy = not alive(o) or dmg >= 20.0 or hits >= 2
									if heavy then
										-- Only a real wanted level (stars from attacking the
										-- officers) lets them turn on the player.
										local wanted_ok = false
										if OPT.wanted_punish and now - last_assault_at >= 2.0 then
											last_assault_at = now
											local cur = wanted_state(ped)
											local lvl = math.max(cur, 2)
											if lvl > cur then
												raise_wanted(ped, lvl)
												log(string.format("player attacked the responding officers: wanted level %d", lvl))
											end
											wanted_ok = lvl >= 1
										else
											local w2 = wanted_state(ped)
											wanted_ok = w2 >= 1
										end
										if wanted_ok then
											-- Only the scene whose officers were attacked
											-- turns on the player; another area's crew keeps
											-- working its own incident.
											for _, v in active do
												if v.svc.key == "police" and v.incident == u.incident and v.scene ~= nil then
													v.scene.player_assault = true
													v.scene.player_attacked_at = now
												end
											end
										end
									else
										log(string.format("player grazed an officer (%.0f damage, hit %d): warning only", dmg, hits))
									end
								end
							end
						end
					end
				end
			end
		end
		U.update_game_time()
	end
	-- Unit polling, a quarter of the list every 0.125 s: every unit is still
	-- polled once per 0.5 s, in the same order and with the same poll counters,
	-- but the scan and threat work of the whole list no longer lands on one
	-- tick. A unit that finished between the snapshot and its slot is skipped.
	poll_slot_left -= dt
	if poll_slot_left <= 0 then
		poll_slot_left = 0.125
		poll_slot = (poll_slot + 1) % 4
		if #poll_units > 0 then
			local ped_slot = me()
			if ped_slot ~= nil then
				local t_units = C.perf_now()
				for i, u in poll_units do
					if (i - 1) % 4 == poll_slot and u.phase ~= "gone" then
						unit_poll(u, ped_slot)
					end
				end
				C.perf("units", t_units)
			end
		end
	end
end)

if type(vise.on_tick) == "function" then
	vise.on_tick(function(dt: number)
		local t_draw = C.perf_now()
		if type(dt) == "number" and dt > 0 and dt < 1 then U.call_draw(dt) else U.call_draw(0.016) end
		C.perf("draw", t_draw)
	end)
end

local function service(key: string): any
	for _, s in SERVICES do
		if s.key == key then return s end
	end
	return nil
end

-- A test hook for AFK test scripts (not used in play): nothing happens until
-- another script calls vise.exports "shrike.test". ("call", key) does what
-- picking that service on the phone does; ("units") tells how the units are
-- doing; ("where") what kind of place you are in.
if type(vise.exports) == "table" and type(vise.exports.provide) == "function" then
	pcall(vise.exports.provide, "shrike.test", function(cmd: any, key: any): any
		if cmd == "call" and type(key) == "string" then
			log("a test script calls " .. key)
			if key == "tow" then
				local ok = T.call_tow()
				play(if ok then "tow" else "busy")
				return ok
			end
			local svc = service(key)
			if svc == nil then return false end
			local ok = M.send(svc)
			play(if ok then svc.line else "busy")
			return ok
		elseif cmd == "units" then
			local out = {}
			local function report(k: string, u: any)
				local sc = u.scene or {}
				out[k] = { phase = u.phase, why = u.why or "", doing = u.doing or "", who = u.who, kind = u.kind or "?",
					stage = if u.tow ~= nil then tostring(u.tow.stage) else "",
					hooked = u.tow ~= nil and u.tow.hooked == true, released = u.tow ~= nil and u.tow.released == true, fixed = u.tow ~= nil and u.tow.fixed == true,
					is_tow = if u.tow ~= nil then tostring(u.tow.is_tow) else "", treated = sc.treated or 0, kneeling = sc.kneeling == true,
					hosing = sc.said_hose == true, fires_out = sc.fires_out or 0, swept = sc.swept == true,
					age = math.floor(C.time.now - u.sent_at) }
				if valid(u.car) then
					local cx, cy, cz = position(u.car :: string)
					out[k].x, out[k].y, out[k].z = cx, cy, cz
				end
			end
			for k, u in C.finished do report(k, u) end
			for k, u in units do report(k, u) end
			return out
		elseif cmd == "patient" and type(key) == "string" then
			COUNT.patient = key -- the next ambulance call is about them
			log("a test script names who the ambulance is for")
			return valid(key)
		elseif cmd == "where" then
			local ped = me()
			local x, y, z = nil, nil, nil
			if ped ~= nil then x, y, z = position(ped) end
			if x == nil or y == nil or z == nil then return nil end
			return D.place_kind(x, y, z)
		elseif cmd == "route" then
			-- Reads the player's own GPS route (slot 0, read-only): the length
			-- dispatch compares with the straight line. Writing a route into a
			-- slot of our own is not possible in this build - the game asserts
			-- inside PATH::_START_SCRIPTED_GPS_ROUTE and the process dies.
			local len = C.gps_route_length()
			log(string.format("route probe: the player's own route reads %s",
				if len ~= nil then string.format("%.0f m", len) else "no route"))
			return len
		end
		return nil
	end)
end

vise.on_unload(function()
	U.phone_detach()
	local tu = C.active_unit("tow")
	if tu ~= nil and tu.phase ~= "gone" and tu.tow ~= nil then T.tow_finish(tu, "the script stopped") end
	for _, u in units do
		if u ~= tu and u.phase ~= "gone" then M.finish(u, "the script stopped") end
	end
	local ped = me()
	if ped ~= nil then call("PLAYER::SET_POLICE_IGNORE_PLAYER", "h,b->", ped, false) end
	call("LAW::_SET_WANTED_SUPPRESSED", "b->", false)
	U.cleanup()
end)

local vise_ver = if type(vise.version) == "function" then tostring(vise.version()) else "?"
log(string.format("loaded, version %s (VISE %s)", VERSION, vise_ver))
-- 2.4.0 reads the game's door table through vise.memory.read instead of the
-- VISE::_DOOR_* natives (each of those is a 3-10 ms table walk). That API is
-- 1.1.0+: say so once instead of failing quietly on an older host.
if type(vise.memory) ~= "table" or type(vise.memory.read) ~= "function" then
	log("Shrike 2.4.0 needs VISE 1.1.0 or newer (vise.memory.read is missing): door forcing is off")
end
