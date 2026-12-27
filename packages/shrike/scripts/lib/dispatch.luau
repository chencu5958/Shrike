local M = {}
-- Shrike dispatch: sending units, spawning them on roads, lights, finish and scene start/end.
local C = require("@/core")
local D = require("@/data")
type Service = any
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
local ground_z = C.ground_z
local gps_route_length = C.gps_route_length
local STUCK_WALK_M = C.STUCK_WALK_M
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
local WALK_M = C.WALK_M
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
local AGENCIES = D.AGENCIES
local FIRE_CREW_OF = D.FIRE_CREW_OF
local FIRE_CREWS = D.FIRE_CREWS
local FIREFIGHTERS = D.FIREFIGHTERS
local MEDICS = D.MEDICS
local MECHANIC = D.MECHANIC
local CIVILIAN_PRESET = D.CIVILIAN_PRESET
local place_kind = D.place_kind
local agency_at = D.agency_at

type Unit = {
	svc: Service,
	car_model: string,
	preset: number?,
	look: { number }?,
	crew_models: { string },
	who: string,
	phase: string,
	polls: number,
	x: number,
	y: number,
	z: number,
	heading: number,
	before: { [string]: string },
	car: string?,
	crew: { string? },
	since: number,
	aim_x: number,
	aim_y: number,
	sent_at: number, -- when it was called
	role: string?, -- nil: the unit you called; "backup" or "swat": one its officers asked for
	doing: string?, -- what the crew is doing on scene (the status line)
	scene: any, -- the on-scene brain's state
	requested: { string }?, -- models asked for (released in finish)
	prog_x: number?, -- where the car was last seen moving
	prog_y: number?,
	prog_at: number?,
	fallbacks: { { string } }?, -- crews to try in turn if one doesn't load
	tow: any, -- the tow truck's job
	refused: number?, -- the poll the game last refused its car
	why: string?, -- why it went (finish)
	kind: string?, -- city, town or rural (how far out it starts)
	patient: string?, -- ems: who the call was about (named by a test script), looked at first
	call_at: { number }?, -- where you called from
	why_not: boolean?, -- ems: already logged why the named patient wasn't taken
	site: any?, -- fixed {x,y,z} anchor (waypoint distraction / remote support)
	incident: any, -- the scene (incident) this unit belongs to
	lead: boolean?, -- the unit running its scene (police)
	distraction: boolean?, -- sent to a map waypoint; fights aggressively there
	blind_n: number?, -- consecutive relay legs that had no road on them
	blind_cap_logged: boolean?,
}

-- Everything the drive watchdog needs, in one table instead of ten fields on the
-- unit: which task is driving (mode), where it was last seen moving, the closest
-- it has been to the target, and the counters the give-up rules read. Same shape
-- as the Rust DriveState in DESIGN.md.
local function new_drive(): any
	return {
		mode = "nav", -- "nav": the game's navmesh drive; "road": the 120 m relay
		fell_back = false, -- the relay was chosen because the navmesh drive failed
		at_x = 0.0, at_y = 0.0, at = 0.0, -- last seen moving
		best = math.huge, best_at = 0.0, -- closest approach to the target
		stalls = 0, -- times it stopped making progress
		repos = false, -- already moved to another street once
		node = false, -- already took the short final leg to the road node
		slow = 0, -- polls standing still near the scene
		blind = 0, -- relay legs in a row with no road on them
		blind_logged = false,
	}
end

-- Start the drive over (a new leg, a new phase): same table, fresh numbers.
local function drive_reset(u: Unit)
	u.drive = new_drive()
end


local function lights(car: string, on: boolean, sound: boolean)
	call("VEHICLE::_SET_VEHICLE_AI_CAN_USE_SIREN", "h,b->", car, on)
	call("VEHICLE::SET_VEHICLE_SIREN", "h,b->", car, on)
	call("VEHICLE::_SET_VEHICLE_SPECIAL_LIGHTS", "h,b->", car, on)
	call("VEHICLE::SET_VEHICLE_HAS_MUTED_SIRENS", "h,b->", car, not sound)
	call("AUDIO::SET_SIREN_WITH_NO_DRIVER", "h,b->", car, on)
	if on and sound then
		call("AUDIO::SET_SIREN_BYPASS_MP_DRIVER_CHECK", "h,b->", car, true)
	end
end

local scene_end: (u: Unit, ped: string?) -> ()

-- Delete only entities this script made (a Shrike car and its crew): claim it
-- as a mission entity, empty the car first, then delete. Ambient world traffic
-- is never touched (DELETE_VEHICLE on those crashes the game).
local function free_script_entity(h: any)
	if not valid(h) then return end
	local hs = h :: string
	call("ENTITY::SET_ENTITY_AS_MISSION_ENTITY", "h,b,b->", hs, true, true)
	local b = buffer.create(16)
	buffer.writestring(b, 0, hs, 16)
	call("ENTITY::DELETE_ENTITY", "buf->", b)
end

-- Hand an entity back to the game instead of deleting it. Used when a unit
-- leaves on its own (the car was just given its drive-away task): it stays in
-- the world, drives off, and the game cleans it up as ambient traffic. A
-- failed spawn or a stuck unit is still deleted outright by the caller.
local function release_script_entity(h: any)
	if not valid(h) then return end
	local hs = h :: string
	-- The crew were spawned with a 10 minute "do not clean this ped up" block
	-- (KEEP_S). Clear it when the ped goes back to the game, or a corpse or a
	-- leftover officer keeps counting against the entity budget for ten
	-- minutes after the unit is gone; the game can then take it once it is out
	-- of view. Vehicles do not carry that block, so only peds get this call.
	local _, kind = call("ENTITY::GET_ENTITY_TYPE", "h->i32", hs)
	if kind == 1 then call("PED::_BLOCK_PED_CLEANUP_FOR_TIME", "h,f32->", hs, 0.0) end
	call("ENTITY::SET_ENTITY_AS_MISSION_ENTITY", "h,b,b->", hs, false, true)
	local b = buffer.create(16)
	buffer.writestring(b, 0, hs, 16)
	call("ENTITY::SET_ENTITY_AS_NO_LONGER_NEEDED", "buf->", b)
end

-- keep = the unit is leaving under its own power (the car already has its
-- drive-away task): release the crew and the car instead of deleting them, or
-- the "driving off" / "flying off" never happens and the unit vanishes in
-- front of the player.
local function finish(u: Unit, why: string, keep: boolean?)
	log(string.format("%s unit: %s", u.svc.key, why))
	u.why = why
	if u.scene ~= nil and not u.scene.ended then scene_end(u, me()) end
	u.phase = "gone"
	if valid(u.car) then lights(u.car :: string, false, false) end
	if u.k9 ~= nil and valid(u.k9) then free_script_entity(u.k9) end
	if u.k9_model ~= nil then
		call("STREAMING::SET_MODEL_AS_NO_LONGER_NEEDED", "u64->", u.k9_model)
	end
	-- Foot units have no car; free whoever is left either way.
	for _, p in u.crew do
		if valid(p) then
			if keep == true then release_script_entity(p) else free_script_entity(p) end
		end
	end
	if valid(u.car) then
		if keep == true then release_script_entity(u.car) else free_script_entity(u.car) end
	end
	for _, m in u.requested or u.crew_models do
		call("STREAMING::SET_MODEL_AS_NO_LONGER_NEEDED", "u64->", m)
	end
end

local AGAIN_S = 60.0 -- the same service can be called again this long after

-- Two different officers from the area's list when it has more than one.
local function pair_of(list: { string }): { string }
	if #list <= 1 then return { list[1], list[1] } end
	local i = math.random(#list)
	local j = math.random(#list - 1)
	if j >= i then j += 1 end
	return { list[i], list[j] }
end

local lua_send_extra: (string, any, any) -> ()
local waypoint_survey: (number, number, number) -> any
-- Declared ahead of send(): the water check for a 911 call from the water runs
-- before the helper definitions further down in this file.
local water_z: (number, number, number?) -> number?

-- Coast Guard: the game's coastguard boat model and two SWAT-capable crew (the
-- same verified tactical models SWAT/NOOSE fall back to), from the asset list.
local COASTGUARD = "0x12AD0BECCB5DE87C"
local COAST_CREW = { "0xE30935864A8FDB5A", "0xF3DE794C9BFD8990" }

local function send(svc: Service, target: any?, opts: any): (boolean, string?, number?, any?)
	local distraction = opts ~= nil and opts.distraction == true
	-- Foot units walk in at the site with no car: used when the waypoint has no
	-- road within reach for a patrol car to start on.
	local foot = opts ~= nil and opts.foot == true
	-- Coast Guard boat unit: used when the waypoint is across or on water.
	local boat = opts ~= nil and opts.boat == true
	-- Coast Guard is a BETA feature (unstable): when its switch is off the boat
	-- is never sent.
	if boat and OPT.coast_guard ~= true then
		log(string.format("%s: Coast Guard is off in BETA settings, not sent", svc.key))
		return false, "no_coast", nil, nil
	end
	-- A target fixes the scene's anchor there (waypoint distraction or a remote
	-- auto-support scene); a normal call keeps following the player.
	local site: any = nil
	if target ~= nil and target.x ~= nil and target.y ~= nil and target.z ~= nil then
		site = { x = target.x, y = target.y, z = target.z }
	end
	-- Fire, EMS and tow drive to a waypoint scene; with no road within reach
	-- (an island, a far bank, water between) they would spawn on the far road
	-- and drive into the sea. Not sent.
	if site ~= nil and svc.key ~= "police" and not boat and waypoint_survey ~= nil then
		local s = waypoint_survey(site.x, site.y, site.z)
		if not s.reachable then
			log(string.format("%s: no road within reach of the waypoint, not sent", svc.key))
			return false, "no_road", nil, nil
		end
	end
	-- The scene this call belongs to: a call to the same place joins that
	-- scene; another place (or the player, no site) is its own scene, so
	-- incidents in different areas run side by side with their own lead,
	-- escalation pool and support calls.
	local inc = C.find_incident(site)
	if inc ~= nil then
		if inc.site ~= nil then site = inc.site end -- one shared anchor per scene
		local called = inc.calls[svc.key]
		if called ~= nil and called.unit ~= nil and called.unit.phase ~= "gone" then
			-- Switching between a normal call and a waypoint distraction is
			-- allowed at once; only repeating the same kind within AGAIN_S is busy.
			local same_mode = (called.unit.distraction == true) == distraction
			if same_mode and C.time.now - called.at < AGAIN_S then
				local wait = AGAIN_S - (C.time.now - called.at)
				log(string.format("%s: already called, %.0f s left", svc.key, wait))
				return false, "busy", wait, nil
			end
		end
		-- A second call to the same scene: the first unit carries on as an
		-- earlier unit, a new one comes and leads the scene.
		local old = if svc.key == "police" then inc.lead else nil
		if old ~= nil and old.phase ~= "gone" then
			old.lead = false
			old.role = old.role or "earlier"
			log(svc.key .. ": called again, another unit comes")
		end
		if distraction then inc.distraction = true end
	else
		inc = C.new_incident(site, distraction)
	end
	local car_model, preset, look, crew, who = svc.car, svc.preset, nil :: { number }?, svc.crew, "the default"
	local fallbacks: { { string } }? = nil
	local ped = me()
	local px, py, pz = nil, nil, nil
	if ped ~= nil then px, py, pz = position(ped) end
	local sx, sy, sz = px, py, pz
	if site ~= nil then sx, sy, sz = site.x, site.y, site.z end
	-- A 911 call from the water (swimming, or on a boat): the Coast Guard boat
	-- answers instead of a patrol car that would drive into the sea. Only when
	-- the caller is really at the water surface (within 4 m of it), so a call
	-- from a bridge or a pier deck still gets a normal patrol car.
	if not boat and not foot and site == nil and svc.key == "police" and OPT.coast_guard == true
		and px ~= nil and py ~= nil and pz ~= nil then
		local gz = ground_z(px, py)
		local wh = water_z(px, py, gz or pz)
		if wh ~= nil and math.abs(pz - wh) <= 4.0 then
			boat = true
		end
	end
	local kind = "?"
	if sx ~= nil and sy ~= nil and sz ~= nil then
		local area
		kind, area = place_kind(sx, sy, sz)
		if svc.key == "police" then
			-- The police of the area the call is in: its car, livery and officers.
			local ag, how = agency_at(sx, sy, sz)
			local ride: Ride = if ag.cars ~= nil then ag.cars[math.random(#ag.cars)] else { car = ag.car, preset = ag.preset, look = ag.look }
			car_model, preset, look = ride.car, ride.preset, ride.look
			if look ~= nil then
				preset = CIVILIAN_PRESET[string.upper(car_model)] or preset
			end
			crew = pair_of(ag.officers)
			who = ag.name .. " police (" .. (if distraction then "waypoint" else how) .. ")"
		elseif svc.key == "fire" then
			-- The area's firefighters; Vice-Dale's, then the medics, if they don't load.
			local county = FIRE_CREW_OF[area] or "vd"
			crew = FIRE_CREWS[county] or FIREFIGHTERS
			fallbacks = if crew == FIREFIGHTERS then { MEDICS } else { FIREFIGHTERS, MEDICS }
			who = AGENCIES[area].name .. " fire (" .. county .. " firefighters)"
		elseif svc.key == "ems" then
			fallbacks = { MEDICS }
			who = AGENCIES[area].name .. " EMS"
		elseif svc.key == "tow" then
			fallbacks = { MECHANIC }
			who = AGENCIES[area].name .. " tow"
		end
	end
	local requested = {}
	if not foot then table.insert(requested, car_model) end
	for _, m in crew do table.insert(requested, m) end
	local patient = nil
	if svc.key == "ems" then
		if opts ~= nil and opts.patient ~= nil then
			patient = opts.patient
		else
			patient = COUNT.patient -- named by a test script
		end
		COUNT.patient = nil -- one call's
	end
	if boat and svc.key == "police" then
		car_model, preset, look = COASTGUARD, nil, nil
		crew = { COAST_CREW[1], COAST_CREW[2] }
		who = "Coast Guard"
		requested = { car_model, crew[1], crew[2] }
	end
	COUNT.older += 1
	local key = svc.key .. "#" .. COUNT.older
	local u = { svc = svc, car_model = car_model, preset = preset, look = look, crew_models = crew, who = who,
		phase = "load", polls = 0, x = 0, y = 0, z = 0, heading = 0, before = {}, drive = new_drive(),
		car = nil, crew = {}, since = C.time.now, sent_at = C.time.now, aim_x = 0, aim_y = 0,
		requested = requested, fallbacks = fallbacks, kind = kind, patient = patient,
		-- Tier 1's second patrol car follows a few seconds later so the two cars
		-- do not spawn on top of each other and race for the same lane.
		delay_backup = if svc.key == "police" then C.time.now + 3.5 else nil,
		call_at = if px ~= nil and py ~= nil and pz ~= nil then { px, py, pz } else nil,
		site = site, distraction = distraction, foot = foot, doing = if foot then "on foot" else nil,
		role = if boat then "boat" else nil,
		incident = inc, lead = svc.key == "police" }
	units[key] = u
	inc.calls[svc.key] = { at = C.time.now, unit = u }
	if svc.key == "police" then inc.lead = u end
	for _, m in requested do
		call("STREAMING::REQUEST_MODEL", "u64->", m)
	end
	log(string.format("sending %s%s%s%s: %s (%s area)", svc.key, (if distraction then " to waypoint" else ""),
		(if foot then " on foot" else ""), (if boat then " by boat" else ""), who, kind))
	return true, nil, nil, u
end

-- Backup and SWAT, asked for by the officers you called (police_poll). As
-- viDuty's: the riot van with four SWAT officers and the tactical gun set.
local RIOT = "0x0BB9FDEFC4BDE3DB"
local SWAT_MODELS = { "0xE30935864A8FDB5A", "0xF3DE794C9BFD8990" }
local SWAT_SVC: Service = { key = "police", label = "SWAT", detail = "SWAT", car = RIOT, preset = nil,
	crew = { SWAT_MODELS[1], SWAT_MODELS[2], SWAT_MODELS[1], SWAT_MODELS[2] }, seats = { -1, 0, 1, 2 },
	line = "police", done = "" }
local TACTICAL_SET, LOADOUT = 0x762C7A39, 0x066532DD
-- Higher tiers, from the game's own asset list (docs/re-deep): NOOSE in a
-- military Patriot with heavy tactical models, a tank, and an armed Buzzard.
local PATRIOT = "0x4F973E5E23201EB3"
local HEAVY_MODELS = { "0xAC206F21E169C079", "0xE3DC50294544F3DB" } -- tacticalheavy_00 (lx, mc)
local NOOSE_SVC: Service = { key = "police", label = "NOOSE", detail = "NOOSE", car = PATRIOT, preset = nil,
	crew = { HEAVY_MODELS[1], HEAVY_MODELS[2], HEAVY_MODELS[1], HEAVY_MODELS[2] }, seats = { -1, 0, 1, 2 }, line = "police", done = "" }
local RHINO = "0x833F7939ECB6A4E3"
local TANK_SVC: Service = { key = "police", label = "Tank", detail = "Tank", car = RHINO, preset = nil,
	crew = { SWAT_MODELS[1] }, seats = { -1 }, line = "police", done = "" }
local BUZZARD = "0x964E35F77D2E6F77"
local AIR_SVC: Service = { key = "police", label = "Air support", detail = "helicopter", car = BUZZARD, preset = nil,
	crew = { "0x6CDD53B4F85A54FC", HEAVY_MODELS[1], HEAVY_MODELS[2] }, seats = { -1, 0, 1 }, line = "police", done = "" }

-- Every police car and officer model Shrike uses (the same game models the
-- native dispatch spawns). Main.luau's John Wick spawn filter blocks native
-- game-hook spawns of these while a Shrike police scene is running; Shrike's
-- own VISE::_CREATE_* spawns (source "vise_native") pass through.
local POLICE_MODELS: { [any]: boolean } = {}
local function add_police_model(m: any)
	if type(m) ~= "string" then return end
	-- Key by numeric hash too: the spawn request may pad or format the hash
	-- differently from the model list.
	local n = tonumber(m)
	if n ~= nil then POLICE_MODELS[n] = true end
	POLICE_MODELS[string.upper(m)] = true
end
-- The default 911 police service (stanierg2 + OFFICERS): the same models the
-- game's own dispatch uses for patrol cars and officers.
for _, svc in SERVICES do
	if svc.key == "police" then
		add_police_model(svc.car)
		for _, c in svc.crew do add_police_model(c) end
	end
end
for _, ag in AGENCIES do
	add_police_model(ag.car)
	for _, o in ag.officers do add_police_model(o) end
	for _, ride in ag.cars or {} do add_police_model(ride.car) end
end
add_police_model(RIOT)
add_police_model(PATRIOT)
for _, m in SWAT_MODELS do add_police_model(m) end
for _, m in HEAVY_MODELS do add_police_model(m) end
M.police_models = POLICE_MODELS

local spawn_point: (Unit, number, number, number) -> boolean

lua_send_extra = function(role: string, _target: any?, inc: any?)
	if inc == nil then
		inc = C.find_incident(nil) or C.new_incident(nil, false)
	end
	local site = inc.site
	local distraction = inc.distraction == true
	local svc = if role == "swat" then SWAT_SVC elseif role == "noose" then NOOSE_SVC
		elseif role == "tank" then TANK_SVC elseif role == "air" then AIR_SVC else SERVICES[1]
	local who = if role == "swat" then "SWAT" elseif role == "noose" then "NOOSE"
		elseif role == "tank" then "the tank" elseif role == "air" then "air support" else "SWAT"
	local car_model, preset, look, crew = svc.car, svc.preset, nil :: { number }?, svc.crew
	local ped = me()
	local px, py, pz = nil, nil, nil
	if ped ~= nil then px, py, pz = position(ped) end
	local sx, sy, sz = px, py, pz
	if site ~= nil then sx, sy, sz = site.x, site.y, site.z end
	local kind = "?"
	if sx ~= nil and sy ~= nil and sz ~= nil then
		kind = place_kind(sx, sy, sz)
		if role ~= "swat" and role ~= "noose" and role ~= "tank" and role ~= "air" then
			local ag = agency_at(sx, sy, sz)
			local ride: Ride = if ag.cars ~= nil then ag.cars[math.random(#ag.cars)] else { car = ag.car, preset = ag.preset, look = ag.look }
			car_model, preset, look = ride.car, ride.preset, ride.look
			if look ~= nil then
				preset = CIVILIAN_PRESET[string.upper(car_model)] or preset
			end
			crew = pair_of(ag.officers)
			who = ag.name .. " police backup"
		end
	end
	COUNT.older += 1
	-- Ground backups to a roadless waypoint walk in there too (like the lead
	-- foot unit); at a water waypoint (sea, a pier, an island) they go in by
	-- Coast Guard boat like the lead boat instead of standing on the water.
	-- Air and tank have nowhere to start and are skipped there.
	local foot = false
	local boat = false
	local survey: any = nil
	if site ~= nil and distraction == true and waypoint_survey ~= nil then
		local s = waypoint_survey(site.x, site.y, site.z)
		survey = s
		if s.water == true then
			if OPT.coast_guard ~= true then
				log(string.format("%s: the waypoint is on water and Coast Guard is off in BETA settings, not sent", role))
				return
			end
			if role == "swat" or role == "noose" or role == "backup" then
				boat = true
			else
				log(string.format("%s: the waypoint is on water, not sent", if role == "air" then "air support" else "tank"))
				return
			end
		elseif not s.reachable then
			if role == "swat" or role == "noose" or role == "backup" then
				foot = true
			else
				log(string.format("%s: no road within reach of the waypoint, not sent", if role == "air" then "air support" else "tank"))
				return
			end
		end
	end
	if boat then
		-- Same Coast Guard boat and tactical crew models as the lead boat.
		car_model, preset, look = COASTGUARD, nil, nil
		crew = { COAST_CREW[1], COAST_CREW[2] }
	end
	local requested = {}
	if not foot then table.insert(requested, car_model) end
	for _, m in crew do table.insert(requested, m) end
	units["police#" .. COUNT.older] = { svc = svc, car_model = car_model, preset = preset, look = look, crew_models = crew, who = who,
		phase = "load", polls = 0, x = 0, y = 0, z = 0, heading = 0, before = {}, drive = new_drive(),
		car = nil, crew = {}, since = C.time.now, sent_at = C.time.now, aim_x = 0, aim_y = 0, role = role, requested = requested,
		kind = kind, site = site, distraction = distraction, foot = foot, boat = boat, doing = if foot then "on foot" else nil,
		incident = inc, lead = false, survey = survey }
	for _, m in requested do
		call("STREAMING::REQUEST_MODEL", "u64->", m)
	end
	log("sending " .. role .. ": " .. who .. (if distraction then " (to waypoint)" else "") .. (if foot then " on foot" else "")
		.. (if boat then " by boat" else ""))
end

local function clear_wanted_guard(ped: string?)
	if ped ~= nil then call("PLAYER::SET_POLICE_IGNORE_PLAYER", "h,b->", ped, false) end
	call("LAW::_SET_WANTED_SUPPRESSED", "b->", false)
end

M.clear_wanted_guard = clear_wanted_guard

-- Support units are always Lua units: the game's own LAW spawn call refused
-- every pure-911 request, so asking it only wasted native calls and log lines.
local function send_extra(role: string, _target: string?, inc: any?)
	lua_send_extra(role, _target, inc)
end

local function send_key(key: string, target: any?, opts: any?): boolean
	for _, svc in SERVICES do
		if svc.key == key then
			local ok = send(svc, target, opts)
			return ok
		end
	end
	return false
end

-- The map waypoint the player set (0,0,0 / inactive means none).
local function waypoint(): (number?, number?, number?)
	local ok, active = call("MAP::IS_WAYPOINT_ACTIVE", "->b")
	if not (ok and active == true) then return nil end
	local ok2, x, y, z = call("MAP::_GET_WAYPOINT_COORDS", "->v3")
	if not ok2 or type(x) ~= "number" or type(y) ~= "number" or type(z) ~= "number" then return nil end
	if not (finite(x) and finite(y) and finite(z)) or (x == 0 and y == 0 and z == 0) then return nil end
	return x, y, z
end

local LEVEL_M = 7.0 -- a car this far off the target's height is on another level

-- A road node for a point: a map waypoint's height can be off the road data
-- (the node search then finds nothing at all), so the point's terrain height
-- and the native's own ground-height fallback (any z <= -200) are tried, and
-- the neighbourhood is probed in rings: a point off the road graph still
-- gets the road near it. A node on another level (an overpass or ramp beside
-- the point) is only used when there is none on the point's own level: a car
-- sent to the overpass can never reach a street-level waypoint.
local function nearest_road(x: number, y: number, z: number): (number?, number?, number?, number)
	local best_x, best_y, best_z, best_d = nil, nil, nil, math.huge -- any level
	local lvl_x, lvl_y, lvl_z, lvl_d = nil, nil, nil, math.huge -- the point's own level
	local function probe(qx: number, qy: number, qz: number)
		local nx, ny, nz = road(qx, qy, qz, x, y)
		if nx == nil or ny == nil or nz == nil then return end
		local d = dist(x, y, nx, ny)
		if d < best_d then best_x, best_y, best_z, best_d = nx, ny, nz, d end
		if math.abs(nz - z) <= LEVEL_M and d < lvl_d then lvl_x, lvl_y, lvl_z, lvl_d = nx, ny, nz, d end
	end
	probe(x, y, z)
	if best_x == nil then
		local gz = ground_z(x, y)
		if gz ~= nil then probe(x, y, gz) end
		if best_x == nil then probe(x, y, -500.0) end
	end
	if lvl_x == nil then
		for _, r in { 30.0, 60.0, 90.0, 120.0, 150.0, 200.0, 250.0 } do
			for i = 0, 7 do
				local a = i * math.pi / 4
				local qx, qy = x + math.cos(a) * r, y + math.sin(a) * r
				probe(qx, qy, ground_z(qx, qy) or z)
			end
			if lvl_x ~= nil then break end
		end
	end
	if lvl_x ~= nil then return lvl_x, lvl_y, lvl_z, lvl_d end
	return best_x, best_y, best_z, best_d
end

-- A dispatch check of the map waypoint: whether a patrol car can reach it (a
-- road within the distance a crew still walks, WALK_M, and within the spawn
-- search reach for the area kind), its distance to the nearest road, and the
-- height to anchor the unit at (terrain height when the map's height found no
-- road node). Cached per waypoint (several entries, so switching between two
-- waypoints does not rescan every frame).
-- Water at (x, y): the water surface height, or nil when there is none.
local function water_at(x: number, y: number, z: number): number?
	local buf = buffer.create(8)
	local ok, hit = call("WATER::GET_WATER_HEIGHT", "v3,buf->b", x, y, z, buf)
	if ok and hit == true then
		local h = buffer.readf32(buf, 0)
		if h == h and math.abs(h) < 1e6 then return h end
	end
	return nil
end

-- Water column at (x, y): GET_WATER_HEIGHT only answers for a point inside the
-- water, and the approximate ground height over open water is the surface
-- itself, so one probe above the ground misses the sea entirely. Probing just
-- below it catches open water; probing deeper catches water under a pier or a
-- low deck. Dry land has no water at any of these heights.
water_z = function(x: number, y: number, gz: number?): number?
	local base = gz or 0.0
	for _, dz in { -2.0, 1.0, -8.0 } do
		local wh = water_at(x, y, base + dz)
		if wh ~= nil then return wh end
	end
	return nil
end

-- Open water on the straight line between two points (a river, a bay): a road
-- bridge has its deck as the terrain height there, so the samples are above the
-- water and a bridge does not count.
local function water_between(x1: number, y1: number, x2: number, y2: number, z: number): boolean
	local len = dist(x1, y1, x2, y2)
	local steps = math.max(2, math.ceil(len / 12.0))
	for i = 1, steps - 1 do
		local t = i / steps
		local sx, sy = x1 + (x2 - x1) * t, y1 + (y2 - y1) * t
		local gz = ground_z(sx, sy)
		if water_z(sx, sy, if gz ~= nil then gz else z) ~= nil then return true end
	end
	return false
end

-- Water around a point: how many of eight directions at radius r have water
-- (water under a pier or deck counts too). A pier, a boardwalk or a small
-- island has water on most sides; a street beside a canal only on one or two.
local function water_around(x: number, y: number, z: number, r: number): number
	local hits = 0
	for i = 0, 7 do
		local a = i * math.pi / 4
		local sx, sy = x + math.cos(a) * r, y + math.sin(a) * r
		local gz = ground_z(sx, sy)
		if water_z(sx, sy, if gz ~= nil then gz else z) ~= nil then hits += 1 end
	end
	return hits
end

-- Dry land at (x, y): the terrain height when it is above the water there (a
-- pier deck counts as dry: its height is well above the water under it).
local function dry_land(x: number, y: number): number?
	local gz = ground_z(x, y)
	if gz == nil then return nil end
	local wh = water_z(x, y, gz)
	if wh == nil or gz >= wh + 0.5 then return gz end
	return nil
end

-- Nearest dry land around a point (rings out, twelve headings each): used to
-- land a Coast Guard boat at a water waypoint instead of dropping the crew
-- into the sea.
local function nearest_land(px: number, py: number, pz: number): (number?, number?, number?)
	for _, r in { 15.0, 25.0, 40.0, 60.0, 80.0, 100.0 } do
		for i = 0, 11 do
			local a = i * math.pi / 6
			local x, y = px + math.cos(a) * r, py + math.sin(a) * r
			local gz = dry_land(x, y)
			if gz ~= nil then return x, y, gz end
		end
	end
	return nil, nil, nil
end

local survey_cache: { [string]: any } = {}
local survey_cache_n = 0
waypoint_survey = function(wx: number, wy: number, wz: number): any
	local key = string.format("%.1f,%.1f,%.1f", wx, wy, wz)
	local hit = survey_cache[key]
	if hit ~= nil then return hit end
	local ground = ground_z(wx, wy)
	local z = wz
	-- Search from the marker height first, preferring a node on that same
	-- level: the closest node by flat distance may be an overpass or ramp
	-- beside it. When the marker sits on a street, its own height is the right
	-- anchor even if the terrain query disagrees: under an overpass the ground
	-- height is the deck above (e.g. 22 for a 5.5 street), and anchoring there
	-- put the whole scene - spawn, road search, same-level checks - up on the
	-- overpass while a 911 call, anchored on the player, stayed correct.
	local nx, ny, nz, d = nearest_road(wx, wy, wz)
	local on_level = nx ~= nil and nz ~= nil and math.abs(nz - wz) <= LEVEL_M
	if not on_level and ground ~= nil and math.abs(ground - wz) > 12.0 then
		-- No road runs at the marker's height and the map height is well off
		-- the terrain (indoors, upstairs, or a bad marker height): anchor on
		-- the terrain instead and search from there.
		z = ground + 0.5
		nx, ny, nz, d = nearest_road(wx, wy, z)
	end
	-- The nearest road node can be on another level (an overpass deck 8 m
	-- above the street): a car sent there cannot get down to the marker, and
	-- one spawned up there loops the ramps for hundreds of metres. Only a
	-- node on the waypoint's own level counts as reachable by car; otherwise
	-- the officers go in on foot at the waypoint.
	on_level = nx ~= nil and nz ~= nil and math.abs(nz - z) <= LEVEL_M
	-- Water: the site itself on or over water (a pier, a boardwalk, the sea),
	-- water on most sides around it (a small island), or open water between
	-- the site and the nearest road (a far bank). A car cannot get there even
	-- when the road node is close on the map; a Coast Guard boat goes instead.
	local wh_site = water_z(wx, wy, ground or z)
	local site_water = wh_site ~= nil
	local around = water_around(wx, wy, z, 22.0)
	local water = site_water or around >= 5 or (nx ~= nil and ny ~= nil and water_between(wx, wy, nx, ny, z))
	local kind = place_kind(wx, wy, ground or wz)
	local spawn = if kind == "city" then SPAWN_M.city elseif kind == "rural" then SPAWN_M.rural else SPAWN_M.town
	-- GPS route length to the waypoint (VISE 1.0.0 / PATH route natives): the
	-- straight-line distance can look tiny while the real road route is far
	-- (an overpass, a barrier or another level between the two points).
	local route_len: number? = nil
	local straight: number? = nil
	local ped = me()
	if ped ~= nil then
		local ppx, ppy = position(ped)
		if ppx ~= nil and ppy ~= nil then
			straight = dist(ppx, ppy, wx, wy)
			route_len = gps_route_length()
		end
	end
	-- The route length is the player's own GPS route (slot 0, read only), not the
	-- car's: a player who set the waypoint from far away, or whose route takes a
	-- loop the car would not, made "route far" fire on an ordinary drive - the
	-- car parked and the crew walked in from 40 m while the road ran right up to
	-- the marker. Only a route several times the straight line counts now.
	local route_far = route_len ~= nil and straight ~= nil and route_len > straight * 4.0 + 250.0
	-- Closest walkable navmesh point to the marker (the game's own ped
	-- navmesh): when the marker itself is off the navmesh (behind a wall, in a
	-- closed yard, on a roof or the wrong side of an overpass) this is where
	-- the crew can actually walk to, and the car parks on the road nearest it.
	local nav_x, nav_y, nav_z = C.navmesh_point(wx, wy, z, 25.0)
	local nav_d = if nav_x ~= nil and nav_y ~= nil then dist(wx, wy, nav_x, nav_y) else nil
	if survey_cache_n >= 24 then
		table.clear(survey_cache)
		survey_cache_n = 0
	end
	survey_cache_n += 1
	hit = {
		key = key,
		reachable = nx ~= nil and on_level and not water and d <= math.min(WALK_M, spawn + SNAP_M),
		road_d = d,
		road_z = nz,
		road_x = nx,
		road_y = ny,
		on_level = on_level,
		z = z,
		water = water,
		site_water = site_water,
		route_len = route_len,
		straight = straight,
		route_far = route_far,
		nav_x = nav_x,
		nav_y = nav_y,
		nav_z = nav_z,
		nav_d = nav_d,
	}
	survey_cache[key] = hit
	return hit
end

local function waypoint_reachable(wx: number, wy: number, wz: number): (boolean, number)
	local s = waypoint_survey(wx, wy, wz)
	return s.reachable, s.road_d
end

-- Waypoint distraction: send police to the player's map waypoint instead of
-- the player. These units take the site as a fixed anchor and aggressively
-- engage armed/gang peds around it (P.police_poll), so the player can draw
-- guards away or start a fight elsewhere. Only called once the player has
-- picked the waypoint as the target; never falls back to a stale waypoint.
-- A waypoint with no road within reach still gets officers: they go in on
-- foot at the waypoint instead of a patrol car.
local function send_distraction(): (boolean, string?, number?)
	local wx, wy, wz = waypoint()
	if wx == nil then
		log("distraction cancelled: no active map waypoint")
		return false, "no_waypoint"
	end
	local s = waypoint_survey(wx, wy, wz)
	-- Water (an island, a far bank, or the waypoint itself on the water): the
	-- Coast Guard boat goes in instead of a patrol car or officers on foot.
	local boat = s.water == true
	if boat and OPT.coast_guard ~= true then
		log("distraction cancelled: the waypoint is on water and Coast Guard is off in BETA settings")
		return false, "no_coast"
	end
	local foot = not boat and not s.reachable
	local nearest = if s.road_d == math.huge then "no road node"
		else string.format("nearest road %.0f m away%s", s.road_d,
			if s.on_level == false and type(s.road_z) == "number"
				then string.format(" (node height %.0f, off the waypoint's level)", s.road_z) else "")
	if s.route_len ~= nil and s.straight ~= nil then
		nearest ..= string.format("; GPS route %.0f m (straight %.0f m)%s", s.route_len, s.straight,
			if s.route_far == true then ", route far - parking and walking" else "")
	elseif s.straight ~= nil then
		nearest ..= string.format("; GPS route unavailable (straight %.0f m)", s.straight)
	end
	if s.nav_d ~= nil then
		nearest ..= string.format("; navmesh point %.0f m from the marker%s", s.nav_d,
			if s.nav_d > 6.0 then " (off navmesh)" else "")
	else
		nearest ..= "; no navmesh within 25 m"
	end
	local ok, why, wait, u = send(SERVICES[1], { x = wx, y = wy, z = s.z }, { distraction = true, foot = foot, boat = boat })
	if ok and u ~= nil and u.incident ~= nil then
		-- Assault mode: a waypoint call is treated as a disturbance in progress
		-- at that point (the scene's alert queue, read by that scene's units),
		-- so the crews attack whoever is around it instead of waiting for a fight.
		if OPT.assault ~= false then
			local alerts = u.incident.alerts
			table.insert(alerts, { x = wx, y = wy, z = s.z, at = C.time.now })
			if #alerts > 4 then table.remove(alerts, 1) end
		end
		log(string.format("distraction: police dispatched to the map waypoint (%.1f, %.1f, %.1f; anchor z %.1f; %s)%s",
			wx, wy, wz, s.z, nearest,
			if boat then ", coast guard boat" elseif foot then ", officers go in on foot" else ""))
	end
	return ok, why, wait
end

-- A start point on a road SPAWN_M[kind] from you (further in the country),
-- tried at closer rings and in a few directions.
-- A new crew member made visible as viDuty and vise-menu do for the people
-- they make (VISE::_CREATE_PED people can come out see-through), and what the
-- game says about them, to the log.
local function show_crew(ped: string, key: string, i: number)
	local _, was = call("ENTITY::IS_ENTITY_VISIBLE", "h->b", ped)
	call("ENTITY::RESET_ENTITY_ALPHA", "h->", ped)
	call("ENTITY::SET_ENTITY_VISIBLE", "h,b->", ped, true)
	call("ENTITY::_ENSURE_ENTITY_IS_HIGH_PRIORITY", "h,b,b->", ped, true, true)
	local _, before = call("ENTITY::GET_ENTITY_ALPHA", "h->i32", ped)
	call("ENTITY::SET_ENTITY_ALPHA", "h,i32,b->", ped, 255, false)
	local _, now = call("ENTITY::IS_ENTITY_VISIBLE", "h->b", ped)
	local _, alpha = call("ENTITY::GET_ENTITY_ALPHA", "h->i32", ped)
	-- Only worth a line when the ped really came out invisible or see-through.
	if was == false or (type(before) == "number" and before < 255) or alpha ~= 255 then
		log(string.format("%s crew %d: the game says visible %s, then %s; alpha %s, then %s",
			key, i, tostring(was), tostring(now), tostring(before), tostring(alpha)))
	end
end

-- A road node this far off the scene's height is another level: an overpass
-- deck is typically 6-8 m above the road under it, so 12 m let the car spawn
-- on the overpass while the street was right there.
local SPAWN_LEVEL_M = 5.0

spawn_point = function(u: Unit, px: number, py: number, pz: number): boolean
	local base = if u.kind == "town" then SPAWN_M.town elseif u.kind == "rural" then SPAWN_M.rural else SPAWN_M.city
	local turn = math.random() * math.pi * 2
	-- Is this node far enough from every other unit's car or crew right now?
	local function spawn_clear(nx: number, ny: number): boolean
		for _, v in units do
			if v ~= u and v.phase ~= "gone" then
				local vx, vy = nil, nil
				if v.car ~= nil and valid(v.car) then vx, vy = position(v.car) end
				if vx == nil and v.crew ~= nil then
					for _, o in v.crew do
						if o ~= nil and valid(o) then
							vx, vy = position(o)
							if vx ~= nil then break end
						end
					end
				end
				if vx ~= nil and vy ~= nil and dist(nx, ny, vx, vy) < 25.0 then return false end
			end
		end
		return true
	end
	-- A waypoint survey already found the nearest road node on the scene's
	-- own level: try it first. The ring search starts probing one spawn
	-- radius out, and a node 35 m from the marker does not snap to a probe
	-- 60 m out - which is how a car landed 83 m away while the survey said
	-- the nearest road was 35 m off (the backup everyone waits for).
	local su = u.survey
	if su ~= nil and su.reachable == true and su.road_x ~= nil and su.road_y ~= nil then
		local rnx, rny, rnz, rh = road(su.road_x, su.road_y, su.road_z or pz, px, py)
		if rnx ~= nil and rny ~= nil and rnz ~= nil and rh ~= nil
			and math.abs(rnz - pz) <= SPAWN_LEVEL_M
			and dist(rnx, rny, px, py) >= MIN_SPAWN_M
			and dist(rnx, rny, su.road_x, su.road_y) <= SNAP_M
			and dry_land(rnx, rny) ~= nil and spawn_clear(rnx, rny) then
			u.x, u.y, u.z, u.heading = rnx, rny, rnz + 0.5, rh
			return true
		end
	end
	-- First a road on the scene's own level (not the overpass above it), then
	-- first a road whose traffic already heads toward you (no U-turn around a
	-- divider or up a ramp the wrong way); any road only if there is none.
	for level = 0, 1 do
		for pass = 0, 1 do
			-- On the scene's own level also search wider rings (100-200 m in
			-- the city) before ever accepting a road on another level: a car
			-- spawned up on an overpass loops the ramps for hundreds of metres
			-- while a street-level road a little farther away drives straight in.
			local n_rings = if level == 0 then #SPAWN_RINGS + 4 else #SPAWN_RINGS
			for ri = 1, n_rings do
				local r = if ri <= #SPAWN_RINGS then base * SPAWN_RINGS[ri]
					else base * ({ 1.35, 1.7, 2.1, 2.5 })[ri - #SPAWN_RINGS]
				for i = 0, 7 do
					local a = turn + i * math.pi / 4
					local tx, ty = px + math.cos(a) * r, py + math.sin(a) * r
					local nx, ny, nz, h, turned = road(tx, ty, pz, px, py)
					if nx == nil or ny == nil or nz == nil or math.abs(nz - pz) > SPAWN_LEVEL_M then
						-- No node there, or the nearest one is on another level (an
						-- overpass or a ramp above/below the scene): ask again from the
						-- probe point's terrain height, which finds the road on the
						-- ground instead. Keep it when it is closer to the scene's
						-- height than what the first query gave.
						local gz = ground_z(tx, ty)
						if gz ~= nil then
							local sx, sy, sz, sh, st = road(tx, ty, gz, px, py)
							if sx ~= nil and sy ~= nil and sz ~= nil and sh ~= nil
								and (nz == nil or math.abs(sz - pz) < math.abs(nz - pz)) then
								nx, ny, nz, h, turned = sx, sy, sz, sh, st
							end
						end
					end
					if nx ~= nil and ny ~= nil and nz ~= nil and h ~= nil
						and (level == 1 or math.abs(nz - pz) <= SPAWN_LEVEL_M)
						and (pass == 1 or turned ~= true)
						and dist(nx, ny, tx, ty) <= SNAP_M and dist(nx, ny, px, py) >= MIN_SPAWN_M
						and dry_land(nx, ny) ~= nil then
						-- Anything already standing on the node (car or crew) blocks it.
						if spawn_clear(nx, ny) then
							u.x, u.y, u.z, u.heading = nx, ny, nz + 0.5, h
							return true
						end
					end
				end
			end
		end
	end
	return false
end

local function scene_start(u: Unit, ped: string, px: number, py: number, pz: number)
	u.scene = { acted = false, quiet_since = C.time.now, threats = {}, suspect_task = {}, warn_at = {}, warn_force = {}, site = { x = px, y = py, z = pz },
		done = {}, patient = nil, drawn = {}, ready = {}, care_from = nil, step = 0, step_at = C.time.now, ignoring = false, ended = false,
		search_from = C.time.now, anchors = {}, had_threat = false, backups = 0, joined = {},
		heat = 0.0, heat_at = C.time.now, threat_heat = {}, pressed_s = 0.0, hurt_at = nil, officer_hp = {} }
	u.doing = "checking"
end

scene_end = function(u: Unit, ped: string?)
	local sc = u.scene
	if sc == nil or sc.ended then return end
	sc.ended = true
	for p, _v in sc.drawn do
		if valid(p) then call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", p, false) end
	end
	table.clear(sc.drawn)
end

local RELAY_M = 120.0 -- leg length for targets the drive task would ignore (>150 m)
local RELAY_BLIND_MAX = 3 -- legs in a row with no road on them (water, a field, a ridge)
-- The navmesh drive (TASK_VEHICLE_GOTO_NAVMESH, see drive_to) is new and
-- unproven in game: after two units fail to get anywhere with it, the session
-- goes back to the road legs for good, so a task that does not drive cannot
-- make every unit stall.
local goto_fail = 0
local goto_ok: boolean? = nil

local function navmesh_failed()
	goto_fail += 1
	if goto_fail >= 2 and goto_ok ~= false then
		goto_ok = false
		log("police unit: the navmesh drive did not work twice, sticking to road legs for this session")
	end
end

local function drive_to(u: Unit, x: number, y: number, z: number)
	local driver, car = u.crew[1], u.car
	if valid(driver) and valid(car) then
		local tow = u.svc.key == "tow" -- no lights: it drives as traffic does
		local tx, ty, tz = x, y, z
		local nx, ny, nz = nil, nil, nil
		-- One survey per target: GPS route farness and the closest walkable
		-- navmesh point to the marker (the game's own ped navmesh). A marker
		-- off the navmesh (behind a wall, in a closed yard, on a roof or the
		-- wrong side of an overpass) aims the car at the road nearest that
		-- reachable point instead of the closest road on the wrong side.
		local survey = if u.distraction == true then waypoint_survey(x, y, z) else nil
		local gx, gy, gz = x, y, z
		if survey ~= nil and survey.nav_x ~= nil and survey.nav_y ~= nil and survey.nav_z ~= nil then
			gx, gy, gz = survey.nav_x, survey.nav_y, survey.nav_z
		end
		if not tow then
			-- Aim at the nearest road to you, not the exact spot (indoors or off
			-- the road a car cannot drive to; aiming there made the driver loop).
			-- A waypoint goes to its road even when that is a walk away: the crew
			-- parks on the nearest road and walks in instead of driving at a
			-- yard, gate or field it cannot cross.
			nx, ny, nz = road(gx, gy, gz, gx, gy)
			-- A node on another level (an overpass above, a tunnel below) is not
			-- the road to the target: retry at the terrain height and keep the
			-- node that sits closest to the target's own level.
			if nx ~= nil and ny ~= nil and nz ~= nil and math.abs(nz - gz) > LEVEL_M then
				local ggz = ground_z(gx, gy)
				if ggz ~= nil then
					local rx, ry, rz = road(gx, gy, ggz, gx, gy)
					if rx ~= nil and ry ~= nil and rz ~= nil and math.abs(rz - gz) < math.abs(nz - gz) then
						nx, ny, nz = rx, ry, rz
					end
				end
			end
			-- A waypoint deep off the road (a yard, a field): road() finds no node
			-- right at the point, so survey the rings around it. Without this the
			-- car had no node to drive to and went straight at the marker from
			-- far away, ignoring the bends of the route.
			if (nx == nil or ny == nil or nz == nil) and u.distraction == true then
				local rx, ry, rz = nearest_road(gx, gy, gz)
				if rx ~= nil and ry ~= nil and rz ~= nil then nx, ny, nz = rx, ry, rz end
			end
			-- A waypoint whose nearest node sits on another level (an overpass or
			-- a ramp beside it): drive to a node on the marker's own level instead,
			-- even if it is farther away - the crew can walk from there.
			if nx ~= nil and ny ~= nil and nz ~= nil and u.distraction == true
				and math.abs(nz - gz) > LEVEL_M then
				local rx, ry, rz = nearest_road(gx, gy, gz)
				if rx ~= nil and ry ~= nil and rz ~= nil and math.abs(rz - gz) <= LEVEL_M then
					nx, ny, nz = rx, ry, rz
				end
			end
			if nx ~= nil and ny ~= nil and nz ~= nil and dist(nx, ny, gx, gy) <= (if u.distraction == true then STUCK_WALK_M else 60.0) then
				tx, ty, tz = nx, ny, nz
			end
		end
		local carx, cary, carz = position(car)
		-- A target off the road network (a yard, a gate, a courtyard reachable
		-- through a wide physical opening) is driven straight at once close:
		-- the road task would follow the map route to a node on the wrong side
		-- of the wall. TASK_VEHICLE_DRIVE_STRAIGHT_TO_POINT really drives at
		-- the point (throttle and steering, verified in game on 1.0.2.1).
		-- Waypoint units only: a normal call to a player who happens to stand
		-- off the road still goes to the nearest road, so the car does not drive
		-- straight at a building and get stuck.
		-- The route to the waypoint can bend: driving straight from far away
		-- ignores the bends and rams walls/fences/kerbs (cars were getting
		-- "blocked" 45-90 m out). When a road node exists, follow the map route
		-- (with its turns) to that node first, and only take the short final
		-- straight leg to the marker once the car is actually at the node.
		local target_off = nx == nil or ny == nil or dist(nx, ny, gx, gy) > 12.0
		local at_node = nx ~= nil and ny ~= nil and carx ~= nil and cary ~= nil
			and dist(carx, cary, nx, ny) <= 18.0
		-- When the GPS route to the waypoint is much longer than the straight
		-- line (an overpass, barrier or other level in between), do not ram
		-- straight at the marker: park at the road node and walk the rest.
		local route_far = survey ~= nil and survey.route_far == true
		-- Straight at the target only when the car has reached the road node
		-- nearest it (or there is no node at all), or is already almost on top
		-- of it (a yard, gate or courtyard opening). A car merely passing on a
		-- road within 45 m of an off-road marker used to be sent straight at
		-- the marker and rammed the walls between; it now keeps following the
		-- road to the node and walks the rest.
		-- Short and slow: 13 m/s (47 km/h) straight at a marker 45 m out is what
		-- put the first car through a hedge and into a tree. The straight task
		-- ignores the road network, so it is only worth it for the last few
		-- metres into a yard or a forecourt.
		if u.distraction == true and not tow and not route_far and carx ~= nil and cary ~= nil
			and dist(carx, cary, gx, gy) <= 25.0
			and target_off
			and (nx == nil or ny == nil or at_node or dist(carx, cary, gx, gy) <= 18.0) then
			local ggz = ground_z(gx, gy)
			local sz = if ggz ~= nil then ggz else gz
			if not u.straight_logged then
				u.straight_logged = true
				log(string.format("%s unit: no road at the target, driving straight at it from %.0f m",
					u.svc.key, dist(carx, cary, gx, gy)))
			end
			u.go_x, u.go_y = gx, gy
			u.aim_x, u.aim_y = x, y
			call("TASK::TASK_VEHICLE_DRIVE_STRAIGHT_TO_POINT", "h,h,v3,f32,f32,u32,b->",
				driver, car, gx, gy, sz, 8.0, 3.0, 0, false)
			return
		end
		-- A far target is handed to the game's own vehicle task, which pathfinds
		-- on its navmesh, instead of being relayed point to point: the script
		-- never computes a route. VISE maps TASK_VEHICLE_GOTO_NAVMESH
		-- ("h,h,v3,f32,u32,f32", corroborated); the build's long-range drive
		-- task (TASK_VEHICLE_DRIVE_TO_COORD_LONGRANGE) is not in its map. The
		-- old 120 m relay hopped in straight lines and dropped legs in fields,
		-- on the wrong bank or on a ridge.
		local far = if carx ~= nil and cary ~= nil then dist(carx, cary, tx, ty) else 0.0
		if far > 130.0 and u.drive.fell_back ~= true and not tow and goto_ok ~= false then
			u.go_x, u.go_y = tx, ty
			u.aim_x, u.aim_y = x, y
			u.drive.mode = "nav" -- so a stall here is counted against the navmesh drive
			call("TASK::TASK_VEHICLE_GOTO_NAVMESH", "h,h,v3,f32,u32,f32->",
				driver, car, tx, ty, tz, DRIVE_V, DRIVE_FLAGS, 8.0)
			return
		end
		u.drive.mode = "road"
		-- Fallback (a navmesh drive that got nowhere twice, see main.luau): the
		-- old legs, one about every 120 m.
		if carx ~= nil and cary ~= nil then
			if far <= 130.0 then
				u.drive.blind = 0
			else
				local k = RELAY_M / far
				local ix, iy = carx + (tx - carx) * k, cary + (ty - cary) * k
				-- A relay point in water, a field or on a ridge may have no road
				-- near it. Its height is the terrain there, or the height along
				-- the line from the car to the target, never the final target's
				-- height (an airborne or underground point the driver ignores).
				local rx, ry, rz = road(ix, iy, ground_z(ix, iy) or tz, tx, ty)
				if rx ~= nil and ry ~= nil and rz ~= nil and dist(rx, ry, ix, iy) <= 35.0 then
					tx, ty, tz = rx, ry, rz
					u.drive.blind = 0
				else
					-- Consecutive roadless legs mean the straight line is not a
					-- driveable route (a bay, a river, a ridge): after a few of
					-- them stop relaying and drive at the target's own road, so
					-- the car cannot hop between the same bank points forever.
					u.drive.blind += 1
					if u.drive.blind <= RELAY_BLIND_MAX then
						local iz = ground_z(ix, iy)
						if iz == nil then
							iz = if type(carz) == "number" then carz + (tz - carz) * k else tz
						end
						tx, ty, tz = ix, iy, iz
					elseif not u.drive.blind_logged then
						u.drive.blind_logged = true
						log(string.format("%s unit: no road along the relay route, aiming straight for the target %.0f m away",
							u.svc.key, far))
					end
				end
			end
		end
		u.go_x, u.go_y = tx, ty
		call("TASK::TASK_VEHICLE_DRIVE_TO_COORD", "h,h,v3,f32,i32,u32,i32,f32,f32->", driver, car, tx, ty, tz,
			if tow then TOW_V else DRIVE_V, 0, 0, if tow then WANDER_FLAGS else DRIVE_FLAGS, 8.0, 0.0)
		u.aim_x, u.aim_y = x, y
	end
end

-- Move a stuck script car once to another street 40-90 m from the caller (and
-- more than 35 m away, out of the player's immediate view), then drive on.
local function reposition(u: Unit, px: number, py: number, pz: number): boolean
	local car, driver = u.car, u.crew[1]
	if not valid(car) or not valid(driver) then return false end
	local turn = math.random() * math.pi * 2
	for _, r in { 55.0, 68.0, 80.0, 48.0 } do
		for i = 0, 7 do
			local a = turn + i * math.pi / 4
			local qx, qy = px + math.cos(a) * r, py + math.sin(a) * r
			local nx, ny, nz, h = road(qx, qy, pz, px, py)
			if nx == nil or ny == nil or nz == nil or h == nil then
				local gz = ground_z(qx, qy)
				if gz ~= nil then nx, ny, nz, h = road(qx, qy, gz, px, py) end
			end
			if nx ~= nil and ny ~= nil and nz ~= nil and h ~= nil
				and dist(nx, ny, px, py) >= 40.0 and dist(nx, ny, px, py) <= 90.0 then
				local clear = true
				for _, v in units do
					if v ~= u and v.phase ~= "gone" and v.x ~= 0 and v.y ~= 0
						and dist(nx, ny, v.x, v.y) < 25.0 then
						clear = false
						break
					end
				end
				if clear then
					call("ENTITY::SET_ENTITY_COORDS_NO_OFFSET", "h,v3,b,b,b,f32->", car :: string, nx, ny, nz + 0.5, false, false, true, 0.0)
					call("ENTITY::SET_ENTITY_HEADING", "h,f32->", car :: string, h)
					call("ENTITY::SET_ENTITY_VELOCITY", "h,v3->", car :: string, 0.0, 0.0, 0.0)
					u.x, u.y, u.z, u.heading = nx, ny, nz + 0.5, h
					drive_to(u, px, py, pz)
					return true
				end
			end
		end
	end
	return false
end

-- Close to you but the car cannot get closer: the crew get out and go on foot.
local function bail_out(u: Unit, ped: string, px: number, py: number, pz: number, flat: number, why: string)
	local car, svc = u.car, u.svc
	lights(car :: string, true, false)
	call("VEHICLE::SET_VEHICLE_HANDBRAKE", "h,b->", car :: string, true)
	local stay_fire = svc.key == "fire" and OPT.cannon and OPT.hose and #u.crew > 1
	for i, p in u.crew do
		if valid(p) and not (i == 1 and stay_fire) then
			if i == 1 then call("TASK::CLEAR_PED_TASKS", "h,b->", p :: string, false) end
			call("TASK::TASK_LEAVE_ANY_VEHICLE", "h,i32,i32->", p, 0, 0)
		end
	end
	-- How many of our own cars are stacked right behind this one: a unit that
	-- stopped in a queue of police cars 50 m out is a different problem from a
	-- unit that hit a fence, and the log has to say which.
	local jam = 0
	local bx, by = position(car :: string)
	if bx ~= nil and by ~= nil then
		for _, v in units do
			if v ~= u and v.phase ~= "gone" and v.car ~= nil and valid(v.car) then
				local vx, vy = position(v.car)
				if vx ~= nil and vy ~= nil and dist(bx, by, vx, vy) <= 20.0 then jam += 1 end
			end
		end
	end
	log(string.format("%s unit (%s): %s %.0f m from %s: getting out on foot%s", svc.key, u.who or "", why, flat,
		(if u.distraction then "the waypoint" else "you"),
		if jam > 0 then string.format(" (%d unit car(s) within 20 m: queued)", jam) else ""))
	u.walked = true -- the "left" check follows the crew, not the abandoned car
	u.phase, u.polls, u.since = "out", 0, C.time.now
	if u.scene == nil then scene_start(u, ped, px, py, pz) end
	if stay_fire then u.scene.gunner = u.crew[1] end
end

-- Coast Guard boat: a start point on open water near the scene (rings out
-- from it, a few headings each), heading toward the scene. water_z probes the
-- water column (open sea, a river, water under a pier); water_around makes
-- sure it is open water and not a puddle: at least five of eight directions at
-- 12 m must be water too. (The old depth test compared the water height with
-- the approximate ground height, which is the water surface itself over the
-- sea, so it never matched and the boat was never spawned.)
local function spawn_water_point(u: Unit, px: number, py: number, pz: number): boolean
	local turn = math.random() * math.pi * 2
	-- Every boat used to take the first ring (25 m) at the same heading and
	-- spawn on top of each other: rings are tried from a random start and a
	-- spot within 28 m of another unit's boat or crew is skipped.
	local rings = { 25.0, 35.0, 55.0, 80.0, 110.0, 150.0, 200.0, 260.0 }
	local start = math.random(#rings)
	for k = 0, #rings - 1 do
		local r = rings[(start + k - 1) % #rings + 1]
		for i = 0, 11 do
			local a = turn + i * math.pi / 6
			local tx, ty = px + math.cos(a) * r, py + math.sin(a) * r
			local gz = ground_z(tx, ty)
			local wh = water_z(tx, ty, gz or pz)
			if wh ~= nil and water_around(tx, ty, wh, 12.0) >= 5 then
				local clear = true
				for _, v in units do
					if v ~= u and v.phase ~= "gone" then
						local vx, vy = nil, nil
						if v.car ~= nil and valid(v.car) then vx, vy = position(v.car) end
						if vx == nil and v.crew ~= nil then
							for _, o in v.crew do
								if o ~= nil and valid(o) then
									vx, vy = position(o)
									if vx ~= nil then break end
								end
							end
						end
						if vx ~= nil and vy ~= nil and dist(tx, ty, vx, vy) < 28.0 then
							clear = false
							break
						end
					end
				end
				if clear then
					u.x, u.y, u.z = tx, ty, wh + 0.2
					u.heading = math.atan2(-(px - tx), py - ty)
					return true
				end
			end
		end
	end
	return false
end

-- TASK_BOAT_MISSION (VISE re-shard verified): ped, boat, target vehicle, p3,
-- x, y, z, missionType, speed, drivingStyle, radius, flags.
-- missionType follows the engine's eVehicleMissionType: 0 is None (the boat
-- just sits there), 4 is GoTo. Flags: 1 StopAtEnd | 2 StopAtShore | 8
-- PreferForward when sailing to a point; 8 | 16 NeverStop | 1024 NeverPause
-- while patrolling. The VISE natives database does not document that enum, so
-- if the boat still does not move the poll switches to VISE's in-game verified
-- TASK_VEHICLE_DRIVE_STRAIGHT_TO_POINT (see boat_poll).
local BOAT_GOTO_FLAGS = 11
local BOAT_PATROL_FLAGS = 1048
local function boat_drive(u: Unit, x: number, y: number, z: number, flags: number?)
	local driver, boat = u.crew[1], u.car
	if valid(driver) and valid(boat) then
		u.boat_goal_x, u.boat_goal_y, u.boat_goal_z = x, y, z
		if u.boat_alt == true then
			call("TASK::TASK_VEHICLE_DRIVE_STRAIGHT_TO_POINT", "h,h,v3,f32,f32,u32,b->",
				driver, boat, x, y, z, 12.0, 3.0, 0, false)
			u.aim_x, u.aim_y = x, y
			return
		end
		call("TASK::TASK_BOAT_MISSION", "h,h,h,h,v3,i32,f32,u32,f32,i32->",
			driver, boat, EMPTY_HANDLE, EMPTY_HANDLE, x, y, z, 4, 12.0, 0, 8.0, flags or BOAT_GOTO_FLAGS)
		-- The task only runs reliably with non-temporary events blocked after it.
		call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", driver, true)
		u.aim_x, u.aim_y = x, y
	end
end

-- Patrol point on a circle around the anchor (about 40 s per lap). While the
-- boat is still far away it sails straight at the anchor first.
local function boat_patrol_point(u: Unit, ax: number, ay: number, az: number): (number, number, number)
	local cx, cy = nil, nil
	if valid(u.car) then cx, cy = position(u.car) end
	if cx ~= nil and cy ~= nil and dist(cx, cy, ax, ay) > 75.0 then
		return ax, ay, az
	end
	u.patrol_a = u.patrol_a or (math.random() * math.pi * 2)
	local a = u.patrol_a + C.time.now * 0.16
	local r = 38.0
	return ax + math.cos(a) * r, ay + math.sin(a) * r, az
end

-- Boat on its way: once it is close to the anchor (or beached / out of time)
-- the crew leaves it and goes in on foot from the landing point.
local function boat_poll(u: Unit, ped: string, ax: number, ay: number, az: number)
	local boat, driver = u.car, u.crew[1]
	if not valid(boat) or not valid(driver) then finish(u, "lost on the way"); return end
	local cx, cy, _cz = position(boat :: string)
	if cx == nil or cy == nil then return end
	local flat = dist(cx, cy, ax, ay)
	local _, speed = call("ENTITY::GET_ENTITY_SPEED", "h->f32", boat :: string)
	local spd = if type(speed) == "number" then speed else 0.0
	-- Progress is whether the boat actually moved since the last poll: its
	-- distance to the anchor changes while circling, so it is not a progress
	-- measure, and a stuck boat used to unload the crew where it stood (200 m
	-- out at sea) as soon as its speed read zero.
	local moved = if u.boat_px ~= nil and u.boat_py ~= nil then dist(cx, cy, u.boat_px, u.boat_py) else 0.0
	u.boat_px, u.boat_py = cx, cy
	if moved >= 0.6 or spd >= 1.5 then
		u.boat_stuck = 0
	else
		u.boat_stuck = (u.boat_stuck or 0) + 1
	end
	u.doing = string.format("by boat %d m", math.floor(flat + 0.5))
	-- Is the anchor on open water (a swimmer, a boat, or a waypoint placed on
	-- the sea) rather than on shore?
	local water_anchor = false
	do
		local gz = ground_z(ax, ay)
		local wh = water_z(ax, ay, gz or az)
		water_anchor = wh ~= nil and math.abs(az - wh) <= 4.0
	end
	-- Patrol around the anchor and shoot from the boat. Used for a 911 call
	-- from the water, and for a water waypoint with no dry land in reach.
	local function hold_fire(why: string)
		u.boat_hold = true
		u.doing = "patrolling, firing from the boat"
		if u.polls % 8 == 0 then
			local tx, ty, tz = boat_patrol_point(u, ax, ay, az)
			boat_drive(u, tx, ty, tz, BOAT_PATROL_FLAGS)
		end
		if u.polls % 4 == 0 then
			local best, best_d = nil, 45.0
			if valid(u.crew[2]) then
				for _, p in C.people_near(ax, ay, az, 45.0, ped) do
					if p ~= ped then
						local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
						if cop ~= true then
							local _, hot = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, ped)
							local _, shooting = call("PED::IS_PED_SHOOTING", "h->b", p)
							local _, armed = call("WEAPON::IS_PED_ARMED", "h,i32->b", p, 7)
							if hot == true or shooting == true or armed == true then
								local x, y = position(p)
								if x ~= nil and y ~= nil then
									local d = dist(x, y, ax, ay)
									if d < best_d then best, best_d = p, d end
								end
							end
						end
					end
				end
			end
			if best ~= nil then
				if u.boat_hold_logged ~= true then
					u.boat_hold_logged = true
					log(string.format("coast guard: %s, firing from the boat", why))
				end
				call("TASK::TASK_VEHICLE_SHOOT_AT_PED", "h,h,f32->", u.crew[2], best, 2.0)
				u.boat_fired = true
				u.boat_quiet_at = nil
			elseif u.boat_fired == true then
				u.boat_quiet_at = u.boat_quiet_at or C.time.now
				if C.time.now - u.boat_quiet_at >= 20.0 then
					finish(u, "sailing off")
				end
			else
				-- Start the waiting clock only once the boat is on station: the
				-- sail over from the spawn point can take a while.
				if flat <= 55.0 then u.boat_wait_at = u.boat_wait_at or C.time.now end
				if u.boat_wait_at ~= nil and C.time.now - u.boat_wait_at >= 45.0 then
					finish(u, "sailing off")
				end
			end
		end
	end
	-- 911 call from the water (swimmer or boat): stay alongside the caller.
	if water_anchor and u.site == nil then
		hold_fire("alongside the caller")
		return
	end
	-- Water waypoint: land the crew on the nearest dry land (shore, pier,
	-- island) instead of dropping them into the sea. Looked up once and cached.
	if water_anchor and u.land_checked ~= true then
		u.land_checked = true
		local lx, ly, lz = nearest_land(ax, ay, az)
		if lx ~= nil then
			u.land_x, u.land_y, u.land_z = lx, ly, lz
		end
	end
	if water_anchor and u.land_x == nil then
		-- Open sea, nothing to land on: patrol and fire from the boat.
		hold_fire("no landing point near the waypoint")
		return
	end
	local land_flat = flat
	if water_anchor and u.land_x ~= nil then
		land_flat = dist(cx, cy, u.land_x, u.land_y)
		u.doing = string.format("to shore %d m", math.floor(land_flat + 0.5))
		if u.polls % 8 == 0 then boat_drive(u, u.land_x, u.land_y, u.land_z) end
	elseif u.polls % 8 == 0 then
		boat_drive(u, ax, ay, az)
	end
	local landed = if water_anchor and u.land_x ~= nil then land_flat <= 12.0 else flat <= 24.0
	local stuck = u.boat_stuck or 0
	-- Fallback when TASK_BOAT_MISSION does not move the boat: VISE's in-game
	-- verified TASK_VEHICLE_DRIVE_STRAIGHT_TO_POINT really drives throttle and
	-- steering toward the point.
	if stuck >= 6 and u.boat_alt ~= true and not landed and flat > 30.0 then
		u.boat_alt = true
		log("coast guard: the boat mission did not move the boat, driving it with the vehicle task instead")
		local tx, ty, tz = ax, ay, az
		if water_anchor and u.land_x ~= nil then tx, ty, tz = u.land_x, u.land_y, u.land_z end
		boat_drive(u, tx, ty, tz)
	end
	-- Only put the crew out when the boat is actually at the shore/anchor: a
	-- boat that cannot move far from it keeps trying instead of unloading the
	-- crew into open water.
	local near_shore = landed or flat <= 30.0 or (water_anchor and u.land_x ~= nil and land_flat <= 24.0)
	if landed or (stuck >= 16 and near_shore) or (u.polls > 90 and near_shore) then
		call("TASK::CLEAR_PED_TASKS", "h,b->", driver, false)
		for _, p in u.crew do
			if valid(p) then call("TASK::TASK_LEAVE_ANY_VEHICLE", "h,i32,i32->", p, 0, 0) end
		end
		local sx, sy, sz = ax, ay, az
		if water_anchor and u.land_x ~= nil then
			-- The waypoint is on the water: the crew lands on the dry shore
			-- beside it and works from there instead of walking into the sea.
			sx, sy, sz = u.land_x, u.land_y, u.land_z
			if u.site ~= nil then u.site = { x = sx, y = sy, z = sz } end
		end
		log(string.format("coast guard: boat at %.0f m from the waypoint, crew going in on foot", flat))
		u.phase, u.polls, u.since = "out", 0, C.time.now
		if u.scene == nil then scene_start(u, ped, sx, sy, sz) end
	elseif stuck >= 60 then
		log(string.format("coast guard: the boat could not get going (%.0f m from the waypoint)", flat))
		finish(u, "sailing off")
	end
end

M.send = send
M.send_extra = send_extra
M.send_key = send_key
M.send_distraction = send_distraction
M.waypoint = waypoint
M.waypoint_reachable = waypoint_reachable
M.waypoint_survey = waypoint_survey
M.call_police = function(): (boolean, string?, number?, any?) return send(SERVICES[1]) end
-- Mark a non-armed suspect for a scene (the other driver in a bad crash, a
-- carjacker): the officers move in and try to arrest them instead of only
-- searching the area. The player is never marked: the game's wanted system
-- handles the player.
M.mark_suspect = function(inc: any, suspect: string, reason: string)
	if inc == nil or suspect == nil or not alive(suspect) then return end
	local _, cop = call("PED::_IS_PED_A_COP", "h->b", suspect)
	if cop == true then return end
	inc.wanted_ped = { ped = suspect, at = C.time.now, reason = reason }
	call("PED::SET_ENABLE_HANDCUFFS", "h,b,b->", suspect, true, true)
	log(string.format("police unit: a suspect was identified for the %s; the officers will try to arrest them", reason))
end
M.show_crew = show_crew
M.free_script_entity = free_script_entity
M.spawn_point = spawn_point
M.spawn_water_point = spawn_water_point
M.boat_drive = boat_drive
M.boat_poll = boat_poll
-- True when a point is in or on the water (a swimmer, a boat, a sea waypoint);
-- false on dry land, a pier deck or a bridge.
M.in_water = function(x: number, y: number, z: number): boolean
	local gz = ground_z(x, y)
	local wh = water_z(x, y, gz or z)
	return wh ~= nil and z <= wh + 1.2
end
M.lights = lights
M.finish = finish
M.scene_start = scene_start
M.scene_end = scene_end
M.drive_to = drive_to
M.bail_out = bail_out
M.navmesh_failed = navmesh_failed
M.drive_reset = drive_reset
M.reposition = reposition
M.SWAT_MODELS = SWAT_MODELS
M.TACTICAL_SET = TACTICAL_SET
M.LOADOUT = LOADOUT
return M
