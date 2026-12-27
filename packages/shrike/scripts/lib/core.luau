-- Shrike core: settings, VISE native wrappers, shared state, constants and helpers.
local About = require("@/about")
local C = { warned = {}, time = { now = 0 }, ped_type = nil }
local units: { [string]: any } = {}

-- The operator's voice and phone sounds are assets/*.opus
-- (tools/make_voice.py makes them).
--
-- Change a setting and save the file: VISE reloads the script at once.

local SETTINGS = {
	-- Medics kneel by the people they treat (false: they treat them standing).
	medics_kneel = true,
	-- Firefighters walk up to each fire and hose it down (false: the fires
	-- near you just go out once they're there).
	firefighters_hose = true,
	-- The fire engine's driver stays in it and aims the truck's water cannon
	-- at each fire while his partner hoses it (the game doesn't let a mod fire
	-- the cannon yet). false: both firefighters get out and hose on foot.
	firetruck_cannon = true,

	-- A "Tow Truck" contact in the phone's Contacts.
	tow_truck = true,
	-- If the game's tow hook won't take the car, the truck carries it fixed
	-- behind it (looks like a tow, without the hook's swing). false: it
	-- leaves without the car.
	tow_fixed_fallback = true,
	-- Automatically send an ambulance when an officer on a police call is hurt
	-- or down, and the fire department when something near the call is on fire.
	auto_ambulance = true,
	auto_fire_department = true,
	-- Give wanted stars when the player rams, punches or shoots officers called
	-- through 911 (1 star for a vehicle hit, 2 for an attack). false: leave it
	-- entirely to the game's own wanted rules.
	wanted_punishment = true,
	-- The tank is only an optional last resort; ordinary street fights top out
	-- at the heavy units and air support. false: never call the tank.
	tank_support = false,
	-- Send the scripted K9 dog out with SWAT/NOOSE.
	k9_support = true,
	-- Waypoint distraction: the crew gets out with weapons drawn and assaults
	-- the area (wider scan, guns in hand) instead of only searching. false:
	-- they search and only fight when they run into armed/hostile people.
	distraction_assault = true,
	-- Bystander reports: passers-by call 911 on their own when they see a
	-- burning car, carjacking, bad crash, armed stranger or a brawl near you.
	-- false: only calls you make (and the response director) bring units out.
	bystander_reports = true,
	-- Player crash exemption: a bad crash caused by your own vehicle is not
	-- reported by bystanders (no police, no EMS, nobody named). false: the
	-- bystander reports it like any other crash (you are still never named as
	-- the suspect; the game's own wanted rules decide your stars).
	player_crash_exempt = true,

	-- BETA (unstable features page): Coast Guard boats for water calls and
	-- water waypoints. false: never send the boat (land police only).
	coast_guard = true,
	-- BETA: John Wick mode. Infantry-only CQB: no air support and no tank,
	-- SWAT/NOOSE waves arrive faster and heavier. false: normal response.
	john_wick = false,
}

-- The package manifest is the single source of truth for the version:
-- vise.mod.version at runtime, and about.luau (generated from the same
-- manifest by tools/sync_about.py) as the fallback for flat/test runs.
local VERSION = if type(About.version) == "string" and About.version ~= "" then About.version else "0.0.0"
if type(vise.mod) == "table" and type(vise.mod.version) == "string" and vise.mod.version ~= "" then
	VERSION = vise.mod.version
end
local DIR = "@/assets/"

local function log(m: string)
	vise.log("shrike: " .. m)
end

local function flag(name: string, default: boolean): boolean
	local v = (SETTINGS :: any)[name]
	if type(v) == "boolean" then
		return v
	end
	log("setting " .. name .. " should be true or false: using " .. tostring(default))
	return default
end

local OPT = {
	kneel = flag("medics_kneel", true),
	hose = flag("firefighters_hose", true),
	cannon = flag("firetruck_cannon", true),
	tow = flag("tow_truck", true),
	tow_fixed = flag("tow_fixed_fallback", true),
	auto_ems = flag("auto_ambulance", true),
	auto_fire = flag("auto_fire_department", true),
	wanted_punish = flag("wanted_punishment", true),
	tank = flag("tank_support", false),
	k9 = flag("k9_support", true),
	assault = flag("distraction_assault", true),
	bystander = flag("bystander_reports", true),
	exempt = flag("player_crash_exempt", true),
	coast_guard = flag("coast_guard", true),
	john_wick = flag("john_wick", false),
}

local DEFAULT_OPT = table.clone(OPT)

-- Saved settings (the Shrike panel writes these): an explicit saved value wins
-- over SETTINGS on the next load.
local function save_setting(key: string, value: boolean)
	if type(vise.storage) == "table" and type(vise.storage.set) == "function" then
		pcall(vise.storage.set, "setting_" .. key, value)
	end
end
if type(vise.storage) == "table" and type(vise.storage.get) == "function" then
	for key in pairs(OPT) do
		local ok, v = pcall(vise.storage.get, "setting_" .. key)
		if ok and type(v) == "boolean" then (OPT :: any)[key] = v end
	end
end

local warned = C.warned
local function call(name: string, sig: string, ...: any): (boolean, any, any, any)
	local ok, a, b, c = pcall(vise.native.call, name, sig, ...)
	if not ok then
		if not warned[name] then
			warned[name] = true
			log(name .. " failed: " .. tostring(a))
		end
		return false, nil, nil, nil
	end
	return true, a, b, c
end

local function valid(h: any): boolean
	return type(h) == "string" and vise.native.handle_valid(h)
end

local function play(name: string)
	if type(vise.audio) == "table" then
		pcall(vise.audio.play, DIR .. name .. ".opus")
	end
end

local function me(): string?
	local ok, ped = call("PLAYER::PLAYER_PED_ID", "->h")
	return if ok and valid(ped) then ped else nil
end

-- VISE 1.0.0 law introspection (CPedECS_C4A): the real wanted level, score and
-- pursuer count stay readable even while the wanted incident is suppressed
-- (PLAYER::GET_PLAYER_WANTED_LEVEL reads 0 then). Requires VISE 1.0.0+.
local function law_state(ped: string): (number, number, number)
	local ok, b, lvl, score, pursuers = pcall(vise.native.call, "VISE::_LAW_GET_PED_STATE", "h->b,i32,i32,i32", ped)
	if ok and b == true then
		return (if type(lvl) == "number" then lvl else 0),
			(if type(score) == "number" then score else 0),
			(if type(pursuers) == "number" then pursuers else 0)
	end
	return 0, 0, 0
end

-- The player's real wanted state: the game native plus law introspection.
-- Returns level, pursuers.
local function wanted_state(ped: string): (number, number)
	local _, w = call("PLAYER::GET_PLAYER_WANTED_LEVEL", "h->i32", ped)
	local lvl = if type(w) == "number" then w else 0
	local ll, _, pursuers = law_state(ped)
	if ll > lvl then lvl = ll end
	return lvl, pursuers
end

local function finite(v: number): boolean
	return v == v and math.abs(v) < 1e6
end

-- Actual driving distance to the player's map waypoint (GPS route slot 0),
-- or nil when the game has no route there. GET_GPS_BLIP_ROUTE_FOUND / LENGTH
-- are corroborated natives; slot 0 is the player's own waypoint.
local function gps_route_length(): number?
	local ok_f, found = call("PATH::GET_GPS_BLIP_ROUTE_FOUND", "->b")
	if ok_f and found == true then
		local ok_l, len = call("PATH::GET_GPS_BLIP_ROUTE_LENGTH", "->i32")
		if ok_l and type(len) == "number" and len > 0 then return len end
	end
	local ok_h, has = call("PATH::_HAS_ROUTE_IN_GPS_SLOT", "i32->b", 0)
	if ok_h and has == true then
		local ok_r, len = call("PATH::_GET_ROUTE_LENGTH_IN_GPS_SLOT", "i32->f32", 0)
		if ok_r and type(len) == "number" and len > 0 then return len end
	end
	return nil
end

-- Closest walkable navmesh point around a position (the game's own ped
-- navmesh, VISE 1.0.0 verified native). Returns nil when no navmesh point is
-- within radius (the native answers {0,0,0} on failure). Used to put waypoint
-- cars and their walk-in target on the reachable side of walls, fences and
-- overpasses when the marker itself is off the navmesh.
local function navmesh_point(x: number, y: number, z: number, radius: number?): (number?, number?, number?)
	local ok, nx, ny, nz = call("PATH::_FIND_CLOSEST_NAVMESH_POINT", "v3,f32,i32->v3", x, y, z, radius or 25.0, 0)
	if ok and type(nx) == "number" and type(ny) == "number" and type(nz) == "number"
		and finite(nx) and finite(ny) and finite(nz)
		and (math.abs(nx) > 0.01 or math.abs(ny) > 0.01 or math.abs(nz) > 0.01) then
		return nx, ny, nz
	end
	return nil, nil, nil
end

local function position(e: string): (number?, number?, number?)
	local ok, x, y, z = call("ENTITY::GET_ENTITY_COORDS", "h,b->v3", e, true)
	if ok and type(x) == "number" then
		return x, y, z
	end
	return nil, nil, nil
end

local function dist(ax: number, ay: number, bx: number, by: number): number
	return math.sqrt((ax - bx) ^ 2 + (ay - by) ^ 2)
end

local VEHICLES = 2 -- ENTITY::_GET_ENTITIES_NEAR_POINT type for vehicles
local FIND_M = 12.0 -- a new car or person is looked for this close to where it was asked
local SPAWN_M = { city = 80.0, town = 110.0, rural = 140.0 } -- units start this far away, on a road, by where you are
local MIN_SPAWN_M = 50.0
local SPAWN_RINGS = { 1.0, 0.88, 0.76, 0.65 } -- shares of SPAWN_M tried in turn: the first with a road on it
local SNAP_M = 45.0 -- a road node further than this from the point asked for is another road
local ARRIVE_M = 22.0 -- the crew get out this close to you
local STAY_S = 75.0 -- on scene this long
local AWAY_M = 140.0 -- you this far away: they leave early
local ACTIVE_M = 500.0 -- a waypoint scene further than this from you is handed to the game (0 = off)
local KEEP_S = 600.0 -- the game does not clean the crew up for this long
local DRIVE_FLAGS = 0xC0236 -- viDuty's Code 3 driving
local DRIVE_V = 30.0
local STOP_V = 3.0 -- the car has slowed to this before the crew get out
local STUCK_S = 6.0 -- moved less than STUCK_M in this long: the driver is sent on again
local STUCK_M = 3.0
local WALK_M = 160.0 -- a blocked crew gets out and walks the rest up to this far; past it the waypoint cannot be walked to
local STUCK_WALK_M = 280.0 -- a car blocked on the way (gate, fence, jam): the crew gets out and walks the rest up to this far
local TOW_V = 16.0 -- the tow truck drives as traffic does
-- near_max: the longest list the game's near-point lookup gave this session
-- (logged when a unit finds nothing); older: units from earlier calls.
local COUNT = { near_max = 0, older = 0, patient = nil :: string? } -- patient: named by a test script
local WANDER_FLAGS = 0x36

-- C.ped_type is shared on C

-- Entities of a kind within r of a point (the game's list in an itemset made
-- and destroyed in this call), with their models (upper case). Past 12 m it
-- also asks at a quarter and half of r: by a busy road the 40 m list left out
-- a hurt man 6 m away and the burning car (live 2026-12-19; a capped list?).
--
-- One scan per point per poll: every police unit of a scene asks for the same
-- centre and radius on the same tick (threat scan, game-cop scan, bystander
-- scan), and a 60-95 m scan of a busy street is a few hundred native calls.
-- The result is kept for a tenth of a second, which covers every caller of
-- one tick and expires long before the next poll (0.5 s), so a caller that
-- keeps the table (a unit's "before" snapshot) never sees it change under it.
-- The tables are read-only: copy one before adding to it.
local NEAR_REUSE_S = 0.1
local near_cache: { [string]: { at: number, t: { [string]: string } } } = {}
local near_cache_n = 0

local function near(kind: number, x: number, y: number, z: number, r: number, getter_name: string?): { [string]: string }
	local getter = getter_name
		or if kind == VEHICLES then "MISC::_GET_VEHICLE_FROM_INDEXED_ITEM" else "MISC::_GET_PED_FROM_INDEXED_ITEM"
	local key = string.format("%d|%.0f|%.0f|%.0f|%.0f|%s", kind, x, y, z, r, getter)
	local cached = near_cache[key]
	if cached ~= nil and C.time.now - cached.at <= NEAR_REUSE_S then
		return cached.t
	end
	local found: { [string]: string } = {}
	for _, rr in (if r > 12 then { r * 0.25, r * 0.5, r } else { r }) do
	local ok_set, set = call("ITEMSETS::CREATE_ITEMSET", "b->i32", true)
	if not ok_set then
		return found
	end
	if call("ENTITY::_GET_ENTITIES_NEAR_POINT", "v3,f32,i32,i32->i32", x, y, z, rr, set, kind) then
		local ok_n, n = call("ITEMSETS::GET_ITEMSET_SIZE", "i32->i32", set)
		if ok_n and type(n) == "number" and n > COUNT.near_max then COUNT.near_max = n end
		if ok_n and type(n) == "number" then
			for i = 0, n - 1 do
				local ok_i, item = call("ITEMSETS::GET_INDEXED_ITEM_IN_ITEMSET", "i32,i32->i32", i, set)
				if ok_i then
					local ok_e, e = call(getter, "i32->h", item)
					if ok_e and valid(e) then
						local ok_m, model = call("ENTITY::GET_ENTITY_MODEL", "h->u64", e)
						found[e] = if ok_m and type(model) == "string" then string.upper(model) else "?"
					end
				end
			end
		end
	end
	call("ITEMSETS::DESTROY_ITEMSET", "i32->", set)
	end
	if near_cache_n >= 96 then
		table.clear(near_cache)
		near_cache_n = 0
	end
	near_cache[key] = { at = C.time.now, t = found }
	near_cache_n += 1
	return found
end

-- Which entity type lists people: the one whose list by you has you in it.
local function find_ped_type(ped: string)
	local x, y, z = position(ped)
	if x == nil or y == nil or z == nil then
		return
	end
	for _, t in { 1, 3 } do
		if near(t, x, y, z, 5.0)[ped] ~= nil then
			C.ped_type = t
			log("entity type " .. t .. " lists people")
			return
		end
	end
end

-- A road node by a point, heading turned to face (to_x, to_y).
local function road(x: number, y: number, z: number, to_x: number, to_y: number): (number?, number?, number?, number?, boolean)
	local pos, dir = buffer.create(16), buffer.create(4)
	local ok, found = call("PATH::GET_CLOSEST_VEHICLE_NODE_WITH_HEADING", "v3,buf,buf,u32->b", x, y, z, pos, dir, 1)
	if not ok or found ~= true then
		return nil, nil, nil, nil
	end
	local nx, ny, nz, h = buffer.readf32(pos, 0), buffer.readf32(pos, 4), buffer.readf32(pos, 8), buffer.readf32(dir, 0)
	if not (finite(nx) and finite(ny) and finite(nz) and finite(h)) then
		return nil, nil, nil, nil
	end
	local turned = false
	if (-math.sin(h)) * (to_x - nx) + math.cos(h) * (to_y - ny) < 0 then
		h += math.pi
		turned = true -- its traffic heads away: the driver would have to U-turn
	end
	return nx, ny, nz, h, turned
end

-- Approximate ground height at a point (nil when the query has no answer).
local function ground_z(x: number, y: number): number?
	local ok, gz = call("PATH::GET_APPROX_HEIGHT_FOR_POINT", "f32,f32->f32", x, y)
	if ok and type(gz) == "number" and finite(gz) and gz > -100.0 and gz < 2000.0 then
		return gz
	end
	return nil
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

local THREAT_M = 70.0
local THREAT_FAR_M = 130.0
local THREAT_COOL_S = 20.0 -- a threat that hasn't fought or shot this long is let go (then searched for)
local DISTRACTION_M = 45.0 -- waypoint assault: how far from the waypoint the sweep looks
local DISTRACTION_FAR_M = DISTRACTION_M + 55.0 -- a threat this far from a waypoint is out of the sweep
local SEARCH_S = 60.0 -- with no one to fight: search around you (or where a threat was lost) this long
local SEARCH_M = 30.0 -- search spots this far around the anchor
local SEARCH_TASK_S = 10.0 -- an officer gets a new search spot this often
-- The heat of a police scene: what dispatch would weigh. It rises while armed
-- people are fighting you or the officers (more for heavier weapons, more of
-- them, officers hurt or down, officers outnumbered, pinned down, civilians
-- close by) and cools off once it is quiet, so a tier comes only while things
-- are still getting worse. Weapon categories from VISE's weapon_catalog.hpp.
local HEAT_ALL = 150.0 -- ceiling of a scene's heat
local HEAT_COOL = 10.0
local WEAPON_HEAT: { [number]: number } = {}
local function weapon_heat(list: { number }, n: number)
	for _, h in list do WEAPON_HEAT[h] = n end
end
-- Named lists: the crew's own loadout is drawn from them (see C.PISTOLS and
-- C.RIFLES), so the hashes live in one place instead of a second copy.
local PISTOLS = { 0x63701876, 0x29EB8AE0, 0xB46F4EFE, 0x362C337E, 0x5875B5DC, 0x58A6DAA2, 0x9FCAD864, 0xA0F6D6A7, 0x7F0243FE,
	0x63900E61, 0xB0942FB7, 0x796A1F2A, 0xA96D4140, 0x40C2BFB8 } -- pistols, revolvers
local RIFLES = { 0xD20C3144, 0x298D4E30, 0x1CDD313E, 0x01B42DD9, 0x5DD5E66D, 0xB371B958, 0xE685E32F, 0xACBF3E81, 0xCF339C0D,
	0x77080F3E, 0x5694B416, 0xA13BCF8E } -- rifles
local PATROL_HEAVY = { 0x78F78BAD, 0x5EA6E528, 0x3B209582, 0x42A2194A, 0x2E40179C, 0x73C0E6BD, 0xF238661C, 0xA4C51AAE } -- SMGs and shotguns a patrol can roll
weapon_heat(PISTOLS, 0.2)
local SMGS = { 0x78F78BAD, 0x5EA6E528, 0x3B209582, 0x42A2194A, 0x9B877501, 0xEDDA1BF8, 0x241C85A2, 0x817F229B }
weapon_heat(SMGS, 0.7)
weapon_heat({ 0x73C0E6BD, 0xF238661C, 0x2E40179C, 0xA4C51AAE, 0x218CBD7D, 0x8A47693C, 0x62315124, 0x6EE185AC, 0xDD26FA33,
	0x3A7F4DE1, 0xF6A49C8C, 0xE33BF980 }, 0.8) -- shotguns
weapon_heat(RIFLES, 1.4)
local MARKSMAN = { 0xF6F083A9, 0x2F824957, 0x13A8DC79, 0x3DB03763, 0xC4E9D4ED }
weapon_heat(MARKSMAN, 1.2)
weapon_heat({ 0xD1882243, 0xF2FB85F4, 0x9C7767FE, 0x7115D13A, 0x1FEF3CBD, 0x9A605B86, 0xCECD88AB, 0x5DDF8E20 }, 2.4) -- heavy, LMGs, launchers
weapon_heat({ 0x82ACE2D4, 0xC24E18BF, 0x517AB3F0, 0x25EAE03C }, 2.6) -- explosives
-- VISE 1.0.0 weapon info fields: a weapon missing from WEAPON_HEAT (modded or
-- new) is classified by its weapon group (GROUP_*) and carry class instead of
-- being treated as an unknown gun. Cached per weapon hash.
local WEAPON_GROUP_HEAT: { [number]: number } = {
	[0xD49321D4] = 0.1, -- GROUP_MELEE
	[0x5C4C5883] = 0.1, -- GROUP_THROWN
	[0x18D5FA97] = 0.2, -- GROUP_PISTOL
	[0xBE5B8969] = 0.2, -- GROUP_REVOLVER
	[0xC6E9A5C5] = 0.7, -- GROUP_SMG
	[0x33431399] = 0.8, -- GROUP_SHOTGUN
	[0x39D5C192] = 1.4, -- GROUP_RIFLE
	[0xB7BBD827] = 1.2, -- GROUP_SNIPER
	[0x992827F7] = 2.4, -- GROUP_LAUNCHER
}
local WEAPON_FIELD_GROUP_HASH = 0x31A9E426 -- joaat("group_hash")
local WEAPON_FIELD_CARRY_CLASS = 0x42CC7C4B -- joaat("carry_class")
local weapon_heat_cache: { [number]: number } = {}
local function weapon_heat_of(w: any): number
	if type(w) ~= "number" then return 0.8 end
	local known = WEAPON_HEAT[w]
	if known ~= nil then return known end
	local cached = weapon_heat_cache[w]
	if cached ~= nil then return cached end
	local heat = 0.8
	local ok, found, group = call("VISE::_WEAPON_INFO_GET_U32", "u32,u32->b,u32", w, WEAPON_FIELD_GROUP_HASH)
	if ok and found == true and type(group) == "number" then
		local g = WEAPON_GROUP_HEAT[group]
		if g ~= nil then
			heat = g
		else
			local okc, fc, carry = call("VISE::_WEAPON_INFO_GET_U32", "u32,u32->b,u32", w, WEAPON_FIELD_CARRY_CLASS)
			if okc and fc == true and type(carry) == "number" then
				heat = if carry >= 3 then 1.0 elseif carry <= 1 then 0.3 else 0.6
			end
		end
	end
	weapon_heat_cache[w] = heat
	return heat
end
local ENGAGE_AGAIN_S = 4.0
local RETARGET_S = 10.0 -- an officer gets the nearest threat again this often
local STALL_S = 6.0 -- an officer who hasn't fired this long is sent in again
local DRAW_M = 45.0 -- attackers turn on officers this close to them
local DRAW_AGAIN_S = 8.0
local JOIN_M = 60.0 -- the game's own police this close to the fight join in
local JOIN_AGAIN_S = 4.0 -- nearby game-spawned police are pointed at the armed threats again this often
-- As viDuty's backup officers (backup.luau fight_ready): AlwaysFight,
-- CanChaseTargetOnFoot, CanFightArmedPedsWhenNotArmed, DisableFlee...; no
-- AlwaysFlee, never flee, use cover, best ability, accuracy 55.
-- Combat attributes that make an officer close in and shoot (the trainer's
-- guard set: 6, 7, 23, 36, 43, 61, 79, plus 17 and 141 for our crews).
local OFFICER_FIGHT = { 6, 7, 17, 23, 36, 43, 61, 79, 141 }
local ALWAYS_FLEE, NEVER_FLEE, USE_COVER = 8, 2, 102
local FIRE_M = 40.0
local HURT_SHARE = 0.95 -- people under this share of their health are patients (0.75 missed one at 67 of 150 live)
local CARE_S = 8.0
local REACH_M = 2.5
local NOTHING_S = 20.0 -- nothing to do: they leave after this long
local QUIET_AFTER_S = 12.0 -- after dealing with it
local MAX_SCENE_S = 240.0
local EMPTY_HANDLE = string.rep("\0", 16)
local GUN = 4 -- IS_PED_ARMED: a gun

local function alive(p: string?): boolean
	if not valid(p) then return false end
	local ok, dead = call("ENTITY::IS_ENTITY_DEAD", "h->b", p)
	return ok and dead == false
end

-- Out of the fight but not dead yet: the game's yellow marker is
-- IS_PED_DEAD_OR_DYING (incapacitated, gets up or dies later), and
-- IS_ENTITY_DEAD stays false until he actually dies. Counting those men as
-- live threats kept the crew shooting bodies on the ground and the threat list
-- never emptied - which is why nobody ever went into the building: the crew
-- only searches once the list is empty.
local function downed(p: string?): boolean
	if not valid(p) then return true end
	local ok, d = call("PED::IS_PED_DEAD_OR_DYING", "h,b->b", p, true)
	return ok and d == true
end

local function crew_of_any(p: string): boolean
	for _, u in units do
		if table.find(u.crew, p) ~= nil or u.k9 == p then return true end
	end
	return false
end

local function people_near(x: number, y: number, z: number, r: number, ped: string): { string }
	local out: { string } = {}
	local kind = C.ped_type
	if kind == nil then return out end
	-- The crew set is built once per call: crew_of_any walked every unit and
	-- crew again for each person in the list, which on a 95 m scan of a busy
	-- street is the inner half of the cost.
	local ours: { [string]: boolean } = {}
	for _, u in pairs(units) do
		for _, o in pairs(u.crew) do
			if type(o) == "string" then ours[o] = true end
		end
		if type(u.k9) == "string" then ours[u.k9] = true end
	end
	for p in near(kind, x, y, z, r) do
		if p ~= ped and not ours[p] then out[#out + 1] = p end
	end
	return out
end

local function health(p: string): (number?, number?)
	local ok_h, h = call("ENTITY::GET_ENTITY_HEALTH", "h->i32", p)
	local ok_m, m = call("PED::GET_PED_MAX_HEALTH", "h->i32", p)
	if ok_h and ok_m and type(h) == "number" and type(m) == "number" and m > 0 then return h, m end
	return nil, nil
end

local function fires_at(x: number, y: number, z: number, r: number): number
	local ok, n = call("FIRE::GET_NUMBER_OF_FIRES_IN_RANGE", "v3,f32->i32", x, y, z, r)
	return if ok and type(n) == "number" then n else 0
end

-- Incidents: one scene each (a call to the player, or a fixed site such as a
-- map waypoint). Every unit belongs to exactly one incident; the lead, the
-- threat/hot/suspect lists, assault alerts, last-known leads and the backup
-- pool are all per incident, so scenes in different areas run side by side
-- without sharing state.
local INCIDENT_R_M = 25.0 -- calls this close to an existing scene join it
local incidents: { [number]: any } = {}
local incident_seq = 0

local function new_incident(site: any?, distraction: boolean?): any
	incident_seq += 1
	local inc = {
		id = incident_seq, site = site, distraction = distraction == true, at = C.time.now,
		lead = nil, calls = {}, alerts = {}, hot = {}, suspects = {}, leads = {}, orphan = nil,
		last_scan = -99.0, alert_log_at = -99.0,
	}
	incidents[incident_seq] = inc
	return inc
end

local function incident_live(inc: any): boolean
	for _, u in units do
		if u.incident == inc and u.phase ~= "gone" then return true end
	end
	return false
end

-- The active scene a call belongs to: a fixed site matches the scene at the
-- same place; a call with no site matches the player-following scene.
local function find_incident(site: any?): any?
	for _, inc in incidents do
		if site == nil then
			if inc.site == nil and incident_live(inc) then return inc end
		elseif inc.site ~= nil
			and dist(site.x, site.y, inc.site.x, inc.site.y) <= INCIDENT_R_M
			and incident_live(inc) then
			return inc
		end
	end
	return nil
end

-- Units of one incident (or all units when inc is nil), optionally of one service.
local function units_in(inc: any?, svc_key: string?): { any }
	local out = {}
	for _, v in units do
		if (inc == nil or v.incident == inc) and (svc_key == nil or v.svc.key == svc_key) then
			table.insert(out, v)
		end
	end
	return out
end

-- The newest active unit of a service, wherever it is.
local function active_unit(svc_key: string): any?
	local best = nil
	for _, v in units do
		if v.svc.key == svc_key and v.phase ~= "gone" then
			if best == nil or (v.sent_at or 0) >= (best.sent_at or 0) then best = v end
		end
	end
	return best
end

-- The active unit of a service inside one incident.
local function active_in(inc: any?, svc_key: string): any?
	if inc == nil then return nil end
	for _, v in units do
		if v.incident == inc and v.svc.key == svc_key and v.phase ~= "gone" then return v end
	end
	return nil
end

-- Drop scenes that have no live unit left.
local function prune_incidents()
	local live: { [any]: boolean } = {}
	for _, v in units do
		if v.phase ~= "gone" and v.incident ~= nil then live[v.incident] = true end
	end
	for id, inc in incidents do
		if not live[inc] then incidents[id] = nil end
	end
end

-- Finished units kept for the test hook (bounded), so "units" still reports
-- the last "gone" state and why after the unit has been removed from play.
local finished: { [string]: any } = {}
local finished_order: { string } = {}
local function remember_finished(key: string, u: any)
	if finished[key] == nil then table.insert(finished_order, key) end
	finished[key] = u
	if #finished_order > 16 then
		local old = table.remove(finished_order, 1)
		finished[old] = nil
	end
end


-- A module that takes names out of another one (`local x = M.x`) checks them
-- once at load, so a missing name stops the package with a clear message
-- instead of killing the tick 20 s later ("attempt to index nil with
-- 'mark_cap'", after police.luau was split into five files).
local function need(name: string, mod: any, ...: string)
	if type(mod) ~= "table" then
		error(string.format("%s: dependency is a %s, not a module", name, type(mod)), 0)
	end
	for i = 1, select("#", ...) do
		local key = select(i, ...)
		if mod[key] == nil then
			error(string.format("%s: %s is missing from the module it reads", name, key), 0)
		end
	end
end

C.log = log
-- Diagnostics: the debug lines (assault state, drive traces, "a threat lost"
-- reasons) are what make a log unreadable in a long session. DEBUG = false
-- silences them; the normal lines (a call, a unit on scene, a door, a fight
-- starting) stay. log_every throttles a line that would otherwise repeat.
C.DEBUG = true
local log_at: { [any]: number } = {}
local log_n = 0
local function log_every(key: any, every: number, line: string): boolean
	if C.DEBUG ~= true then return false end
	local now = C.time.now
	local last = log_at[key]
	if last ~= nil and now - last < every then return false end
	if last == nil then
		-- The key is usually a scene table, and a scene is one per unit: drop
		-- the whole map once it has grown past any realistic number of scenes.
		log_n += 1
		if log_n > 256 then
			table.clear(log_at)
			log_n = 1
		end
	end
	log_at[key] = now
	log(line)
	return true
end
C.log_every = log_every

C.need = need
C.VERSION = VERSION
C.OPT = OPT
C.save_setting = save_setting
local function reset_settings()
	for key, value in DEFAULT_OPT do
		(OPT :: any)[key] = value
		save_setting(key, value)
	end
end
C.reset_settings = reset_settings
C.warned = warned
C.call = call
C.valid = valid
C.play = play
C.me = me
C.law_state = law_state
C.wanted_state = wanted_state
C.gps_route_length = gps_route_length
C.navmesh_point = navmesh_point
C.position = position
C.dist = dist
C.near = near
C.find_ped_type = find_ped_type
C.finite = finite
C.road = road
C.ground_z = ground_z
C.pair_of = pair_of
C.alive = alive
C.crew_of_any = crew_of_any
C.downed = downed
C.people_near = people_near
C.health = health
C.fires_at = fires_at
C.weapon_heat = weapon_heat
C.weapon_heat_of = weapon_heat_of
C.WEAPON_HEAT = WEAPON_HEAT
C.PISTOLS = PISTOLS
C.RIFLES = RIFLES
C.SMGS = SMGS
C.MARKSMAN = MARKSMAN
C.PATROL_HEAVY = PATROL_HEAVY
-- The 2.4-heat pool mixes MGs with launchers in this build's catalog;
-- a NOOSE gunner gets an MG, not a rocket tube. Classified once at
-- startup by the weapon-info group field (the same query the heat
-- fallback uses); with no info at all the pool stays as-is - better
-- a heavy gun than an empty hand.
local LMGS: { number } = {}
local heavy_pool = { 0xD1882243, 0xF2FB85F4, 0x9C7767FE, 0x7115D13A, 0x1FEF3CBD, 0x9A605B86, 0xCECD88AB, 0x5DDF8E20 }
for _, h in heavy_pool do
	local ok, found, group = call("VISE::_WEAPON_INFO_GET_U32", "u32,u32->b,u32", h, WEAPON_FIELD_GROUP_HASH)
	if ok and found == true and type(group) == "number" and group ~= 0x992827F7 then
		table.insert(LMGS, h)
	end
end
if #LMGS == 0 then LMGS = heavy_pool end
C.LMGS = LMGS
C.units = units
C.incidents = incidents
C.new_incident = new_incident
C.find_incident = find_incident
C.units_in = units_in
C.active_unit = active_unit
C.active_in = active_in
C.prune_incidents = prune_incidents
C.finished = finished
C.remember_finished = remember_finished
C.COUNT = COUNT
C.VEHICLES = VEHICLES
C.FIND_M = FIND_M
C.SPAWN_M = SPAWN_M
C.MIN_SPAWN_M = MIN_SPAWN_M
C.SPAWN_RINGS = SPAWN_RINGS
C.SNAP_M = SNAP_M
C.ARRIVE_M = ARRIVE_M
C.STAY_S = STAY_S
C.AWAY_M = AWAY_M
C.ACTIVE_M = ACTIVE_M
C.KEEP_S = KEEP_S
C.DRIVE_FLAGS = DRIVE_FLAGS
C.DRIVE_V = DRIVE_V
C.STOP_V = STOP_V
C.STUCK_S = STUCK_S
C.STUCK_M = STUCK_M
C.WALK_M = WALK_M
C.STUCK_WALK_M = STUCK_WALK_M
C.TOW_V = TOW_V
C.WANDER_FLAGS = WANDER_FLAGS
C.AGAIN_S = AGAIN_S
C.THREAT_M = THREAT_M
C.THREAT_FAR_M = THREAT_FAR_M
C.THREAT_COOL_S = THREAT_COOL_S
C.DISTRACTION_M = DISTRACTION_M
C.DISTRACTION_FAR_M = DISTRACTION_FAR_M
C.SEARCH_S = SEARCH_S
C.SEARCH_M = SEARCH_M
C.SEARCH_TASK_S = SEARCH_TASK_S
C.HEAT_ALL = HEAT_ALL
C.HEAT_COOL = HEAT_COOL
C.ENGAGE_AGAIN_S = ENGAGE_AGAIN_S
C.RETARGET_S = RETARGET_S
C.STALL_S = STALL_S
C.DRAW_M = DRAW_M
C.DRAW_AGAIN_S = DRAW_AGAIN_S
C.JOIN_M = JOIN_M
C.JOIN_AGAIN_S = JOIN_AGAIN_S
C.OFFICER_FIGHT = OFFICER_FIGHT
C.ALWAYS_FLEE = ALWAYS_FLEE
C.NEVER_FLEE = NEVER_FLEE
C.USE_COVER = USE_COVER
C.FIRE_M = FIRE_M
C.HURT_SHARE = HURT_SHARE
C.CARE_S = CARE_S
C.REACH_M = REACH_M
C.NOTHING_S = NOTHING_S
C.QUIET_AFTER_S = QUIET_AFTER_S
C.MAX_SCENE_S = MAX_SCENE_S
C.EMPTY_HANDLE = EMPTY_HANDLE

-- Section timing for the next log: two clock reads per section, and one line
-- when a section overruns the tick. Temporary diagnostics for the 200 ms
-- hitch seen at waypoint assaults - delete once it is found.
local perf_at: { [string]: number } = {}
local PERF_MS = 3.0
local function perf_now(): number
	return vise.time.clock()
end
local function perf(name: string, t0: number)
	local ms = (vise.time.clock() - t0) * 1000.0
	if ms >= PERF_MS then
		local last = perf_at[name]
		if last == nil or C.time.now - last >= 2.0 then
			perf_at[name] = C.time.now
			log(string.format("perf: %s %.1f ms", name, ms))
		end
	end
end
C.perf_now = perf_now
C.perf = perf
C.GUN = GUN

-- Every number the behaviour depends on, in one table (DESIGN.md, section 9
-- step 5): the Rust Core reads this as its config instead of re-deriving the
-- constants from the Luau. The director's pacing numbers are the other half of
-- the same idea and already live in one table of their own (director.CONFIG).
C.TUNING = {
	-- threat list and engagement (DESIGN.md section 2)
	threat_m = THREAT_M,
	threat_far_m = THREAT_FAR_M,
	threat_cool_s = THREAT_COOL_S,
	distraction_m = DISTRACTION_M,
	distraction_far_m = DISTRACTION_FAR_M,
	engage_again_s = ENGAGE_AGAIN_S,
	retarget_s = RETARGET_S,
	stall_s = STALL_S,
	-- searching
	search_s = SEARCH_S,
	search_m = SEARCH_M,
	search_task_s = SEARCH_TASK_S,
	-- scene pacing and heat
	heat_cool = HEAT_COOL,
	active_m = ACTIVE_M,
	arrive_m = ARRIVE_M,
	stay_s = STAY_S,
	keep_s = KEEP_S,
	again_s = AGAIN_S,
}
return C
