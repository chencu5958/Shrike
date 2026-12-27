local P = {}
-- Shrike police: threat handling, active searching, passing police, backup/heat escalation, tank and air support.
local C = require("@/core")
local Doors = require("@/doors")
local M = require("@/dispatch")
local Ctx = require("@/police_ctx")
local off_of = Ctx.off_of
local interior_id_at = Ctx.interior_id_at
local inside_point = Ctx.inside_point
local inside_entity = Ctx.inside_entity
local nearby_interiors = Ctx.nearby_interiors
local draw_weapon = Ctx.draw_weapon
local given_weapon = Ctx.given_weapon
local is_lead = Ctx.is_lead
local leads_of = Ctx.leads_of
local push_lead = Ctx.push_lead
local UNARMED_WEAPON = Ctx.UNARMED_WEAPON
local Sup = require("@/police_support")
local tank_poll = Sup.tank_poll
local air_poll = Sup.air_poll
local auto_support = Sup.auto_support
local Scan = require("@/police_scan")
local scan_shared_threats = Scan.scan_shared_threats
local distraction_scan = Scan.distraction_scan
local DISTRACTION_FAR_M = C.DISTRACTION_FAR_M
local Search = require("@/police_search")
local walk_direct = Search.walk_direct
local search_poll = Search.search_poll
local contain_poll = Search.contain_poll
local contain_post = Search.contain_post
local pursuit_poll = Search.pursuit_poll
local wanted_poll = Search.wanted_poll
local Eng = require("@/police_engage")
local self_target = Eng.self_target
local task_self_def = Eng.task_self_def
local mark_hostile = Eng.mark_hostile
local FIGHT_TASK = Eng.FIGHT_TASK
local COMBAT_FLAGS = Eng.COMBAT_FLAGS
local COMBAT_THREAT = Eng.COMBAT_THREAT
local COMBAT_DURATION = Eng.COMBAT_DURATION
local hostiles_ok = Eng.hostiles_ok
local Dir = require("@/director")
C.need("police", Ctx, "off_of", "interior_id_at", "UNARMED_WEAPON", "draw_weapon", "given_weapon", "inside_entity", "inside_point", "is_lead", "leads_of", "nearby_interiors", "push_lead")
C.need("police", Sup, "air_leave", "air_poll", "auto_support", "heli_task", "tank_poll")
C.need("police", M, "call_police", "mark_suspect", "send_extra", "send_key")
C.need("police", Doors, "near", "request")
C.need("police", Dir, "CONFIG", "mark_cap", "new", "step")
C.need("police", Scan, "HOT", "distraction_scan", "scan_shared_threats")
C.need("police", Search, "pursuit_poll", "search_poll", "walk_direct", "wanted_poll", "contain_poll", "contain_post")
C.need("police", Eng, "COMBAT_DURATION", "COMBAT_FLAGS", "COMBAT_THREAT", "FIGHT_TASK", "mark_hostile", "self_target", "task_self_def")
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
local HEAT_ALL = C.HEAT_ALL
local HEAT_COOL = C.HEAT_COOL
local ENGAGE_AGAIN_S = C.ENGAGE_AGAIN_S
local RETARGET_S = C.RETARGET_S
local STALL_S = C.STALL_S
-- A man the fight task could not reach twice (behind a wall, or reported in
-- interior coordinates) is left alone for this long, so the officer picks
-- someone else or searches the building instead of being handed the same
-- unreachable target every RETARGET_S.
local COLD_S = 10.0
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
-- How far an officer considers a target at all. The threat list itself keeps
-- entries out to 130 m (a chase), but shooting at a man 80 m away through a
-- crowd is not what a police officer does: pick from inside this.
local ENGAGE_RANGE = 70.0
-- The multi-target combat task's scan radius around the officer.
local HATED_RADIUS = 90.0
-- CTaskCombat's task-tree id in this build (the script task id 21 is a different space).
local COMBAT_TASK_ID = 402

-- Ready to fight, once: and they react to being attacked on their own.
-- Threat flags for an officer's own fight task: heavies advance and shoot,
-- a patrol pair takes cover. One place, so every task agrees.
local function threat_flags_for(role: string?): number
	return if role == "swat" or role == "noose" or role == "tank" then COMBAT_THREAT else 0
end

local function police_ready(sc: any, o: string)
	if sc.ready[o] then return end
	sc.ready[o] = true
	for _, a in OFFICER_FIGHT do
		call("PED::SET_PED_COMBAT_ATTRIBUTES", "h,i32,b->", o, a, true)
	end
	call("PED::SET_PED_COMBAT_ATTRIBUTES", "h,i32,b->", o, ALWAYS_FLEE, false)
	call("PED::SET_PED_FLEE_ATTRIBUTES", "h,i32,b->", o, NEVER_FLEE, true)
	-- No cover for anyone: the patrol pair kept USE_COVER and held behind the
	-- car while the fight was 20 m off - the "only the heavies push" stand the
	-- log keeps showing (fightTask=1 shooting=false for a whole assault). The
	-- advance flag in the fight task already asks for cover-free pushing.
	call("PED::SET_PED_COMBAT_ATTRIBUTES", "h,i32,b->", o, USE_COVER, false)
	-- The bodyguard set from the trainer (configure_guard): these config flags
	-- and combat range are what make a ped actually fire on a target handed to
	-- TASK_COMBAT_PED instead of only drawing the gun and shouting warnings.
	for _, f in { { 222, true }, { 724, true }, { 183, false }, { 33, false }, { 223, false }, { 41, false } } do
		call("PED::SET_PED_CONFIG_FLAG", "h,i32,b->", o, f[1], f[2])
	end
	-- Three gates this build checks before a cop turns on a ped and keeps the
	-- fight: two engagement gates (a fighting cop never had them cleared, and
	-- one that failed them stood aiming instead of firing) and keep-task, so
	-- the game's own task management does not drop the fight mid-way.
	call("PED::SET_PED_CONFIG_FLAG", "h,i32,b->", o, 50, false)
	call("PED::SET_PED_COMBAT_ATTRIBUTES", "h,i32,b->", o, 88, false)
	call("PED::SET_PED_KEEP_TASK", "h,b->", o, true)
	call("PED::SET_PED_COMBAT_ATTRIBUTES", "h,i32,b->", o, 8, false)
	call("PED::SET_PED_COMBAT_ABILITY", "h,i32->", o, 2)
	call("PED::SET_PED_ACCURACY", "h,i32->", o, 85)
	-- Offensive movement + far combat range so the native combat AI closes in
	-- and fires instead of standing around aiming without shooting.
	call("PED::SET_PED_COMBAT_MOVEMENT", "h,i32->", o, 2)
	call("PED::SET_PED_COMBAT_RANGE", "h,i32->", o, 3)
	call("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", o, false)
end


-- Peds fighting the player or any officer, or shooting, remembered for a few seconds.
local function police_poll(u: Unit, ped: string, px: number, py: number, pz: number): boolean
	local sc = u.scene
	-- Ready from the start, so they react to being shot at at once (the tank's
	-- driver stays as he is, in the tank).
	for _, o in u.crew do
		if alive(o) and u.role ~= "tank" then
			police_ready(sc, o :: string)
		end
	end
	-- A downed or dead officer publishes his killer to the scene's shared
	-- threat list: the man who shot him is not visible to the other crews'
	-- own checks, and who killed a cop is exactly the data one officer
	-- learns that the others cannot. The player as killer stays with the
	-- wanted-punish path, which already owns that case; a vehicle is not a
	-- target the crews can fight.
	sc.killer_shared = sc.killer_shared or {}
	for _, o in u.crew do
		local os = o :: string
		if sc.killer_shared[os] ~= true and (not alive(os) or C.downed(os)) then
			sc.killer_shared[os] = true
			local okk, killer = call("PED::GET_PED_SOURCE_OF_DEATH", "h->h", os)
			if okk and type(killer) == "string" and killer ~= C.EMPTY_HANDLE and valid(killer) then
				local okt, kind = call("ENTITY::GET_ENTITY_TYPE", "h->i32", killer)
				local _, kcop = call("PED::_IS_PED_A_COP", "h->b", killer)
				if okt and kind == 1 and kcop ~= true and killer ~= ped then
					sc.threats[killer] = C.time.now
					if u.incident ~= nil then u.incident.under_fire = C.time.now end
					-- And crews with no pressure of their own are sent to back
					-- the downed officer: the kill site goes in as a search
					-- anchor and a lead, so the nearest idle crew moves there
					-- instead of holding its original post.
					local kx, ky, kz = position(killer)
					if kx ~= nil and ky ~= nil then
						table.insert(sc.anchors, { kx, ky, kz or pz })
						if #sc.anchors > 8 then table.remove(sc.anchors, 1) end
					end
					push_lead(u, kx or px, ky or py, kz or pz, "officer down", killer)
					if is_lead(u) then
						log("police unit: an officer is down - the shooter is shared with every crew on this scene")
					end
				end
			end
		end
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
				local okd, hit = call("ENTITY::HAS_ENTITY_BEEN_DAMAGED_BY_ENTITY", "h,h,b,b->b", os, ped, false, false)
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
			if sc.off ~= nil then
				for _, r in pairs(sc.off) do
					r.tasked = nil
					r.target = nil
				end
			end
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
		-- These peds are in the COP group, so the engine's own wanted AI reacts
		-- to a wanted player by itself - which is how a wanted player who never
		-- fired a shot got shot at while the real shooters were ignored. Blocking
		-- is on for every officer unless the player actually attacked this crew;
		-- the script's threat list still tasks them normally.
		do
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
						off_of(sc, os).tasked = nil
						off_of(sc, os).target = nil
						off_n += 1
					end
				end
			end
			sc.calm = true
			if off_n > 0 and is_lead(u) then
				C.log_every(sc, 5.0, "police unit: officers pulled off the player")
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
					draw_weapon(key, u.role == "swat" or u.role == "noose", u.role)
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
	local t_scan = C.perf_now()
	scan_shared_threats(u, ped, px, py, pz)
	C.perf("scan", t_scan)
	-- Self-defence range is measured from the real player even for a unit whose
	-- scene anchor is a distant waypoint.
	local spx, spy = px, py
	if u.distraction == true then
		local mx, my = position(ped)
		if mx ~= nil and my ~= nil then spx, spy = mx, my end
	end
	for p, at in shared_hot do
		if sc.threats[p] == nil and is_lead(u) and C.DEBUG == true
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
		-- The door nearest the waypoint: one _DOOR_FIND_NEAREST lookup, not a
		-- sweep of the whole 1250-door table. A wide radius was pointless now
		-- that the lookup returns a single door, and the officers ask again at
		-- their own feet (4-12 m) when they stall at a doorway.
		if u.polls % 20 == 0 then Doors.request(px, py, pz, 15.0) end
	end
	-- Assault diagnostics: every 10 s say how many targets the unit holds and
	-- what its officers' fight task state is (running / none) and if they fire.
	-- `sc.threats` is keyed by ped handle, so `#sc.threats` is always 0 and this
	-- diagnostic never printed: count the entries instead.
	local held = 0
	for _ in sc.threats do held += 1 end
	if C.DEBUG == true and u.distraction == true and OPT.assault ~= false and is_lead(u) and held > 0
		and (sc.assault_dbg_at == nil or C.time.now - sc.assault_dbg_at >= 10.0) then
		sc.assault_dbg_at = C.time.now
		local parts: { string } = {}
		for _, o in u.crew do
			if alive(o) then
				local ok_ts, ts = call("TASK::GET_SCRIPT_TASK_STATUS", "h,u32->i32", o, FIGHT_TASK)
				local _, shooting = call("PED::IS_PED_SHOOTING", "h->b", o)
				-- What it is aimed at and how far: a target 40 m away inside a
				-- building explains a fight task that never fires.
				local tgt = off_of(sc, o).target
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
				-- Which weapon, not just "gun": a patrol officer carrying both a
				-- pistol and the trunk shotgun is exactly the case that went wrong
				-- (the game's "best weapon" answer is the pistol), so the log shows
				-- the hash that was given and the one the game calls best.
				-- GET_BEST_PED_WEAPON reads 0 for a weapon given by VISE's give-item
				-- task even when the ped owns it (item_give.hpp says so), so ask
				-- HAS_PED_GOT_WEAPON about the hash we handed over: "best=-" alone
				-- looked like an unarmed crew and sent three rounds of fixes after
				-- the wrong thing.
				local given_h = given_weapon[o]
				local has_given = false
				if given_h ~= nil then
					local okh, has = call("WEAPON::HAS_PED_GOT_WEAPON", "h,u32,b->b", o, given_h, false)
					has_given = okh == true and has == true
				end
				local best_h = if type(gw) == "number" and gw ~= 0 and gw ~= UNARMED_WEAPON then gw else nil
				local gun = if has_given
					then string.format("gun 0x%X", given_h)
					elseif best_h ~= nil then string.format("gun 0x%X (best)", best_h)
					elseif armed then "gun (not in hand)"
					else "NO GUN"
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
	-- Mutual aid: a fight another scene is in is picked up by this crew too
	-- when it is within reach. The scan list is per incident, so a crew called
	-- for something else used to stand next to a firefight and see nothing;
	-- every scan also writes its hot peds to one module-wide list.
	for p, at in Scan.HOT do
		if u.polls % 2 == 0 and sc.threats[p] == nil and C.time.now - at <= THREAT_COOL_S then
			local hx, hy = position(p)
			if hx ~= nil and hy ~= nil and near_unit(hx, hy) then
				sc.threats[p] = at
				if is_lead(u) then
					C.log_every(sc, 5.0, "police unit: a fight nearby (another scene) - joining in")
				end
			end
		end
	end
	local list: { string } = {}
	local list_pos: { [string]: { number } } = {}
	shared_hot[ped] = nil
	for p, at in sc.threats do
		if p == ped then sc.threats[p] = nil continue end
		local x, y, z = position(p)
		-- Dead or on the ground dying (the yellow marker): either way he is out of
		-- the fight. Only IS_ENTITY_DEAD here meant a downed man stayed in the
		-- list, the crew kept firing at him, and the search never started.
		local gone = not alive(p) or C.downed(p)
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
		-- ... and only while he is the one doing the shooting: a wanted player
		-- who stopped (or never started) is not the priority while a crowd of
		-- shooters is still firing - the crew clears them first, then comes back.
		local fresh_hit = C.time.now - (sc.player_attacked_at or -99) <= 8.0
		sc.player_ok = fresh_hit and ((#list == 0) or (pheat >= arms))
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
				draw_weapon(o :: string, u.role == "swat" or u.role == "noose", u.role)
			end
		end
	end
	if sc.player_assault == true and #list == 0 then
		local self_busy = false
		for _, o in u.crew do
			if alive(o) and self_target(sc, o :: string, ped, spx, spy) then
				task_self_def(sc, o :: string, ped, threat_flags_for(u.role))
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
			-- Only when the target changes: re-issuing the same charge every
			-- couple of seconds restarts the task, and a restarted charge task
			-- never reaches the target (the same trap as the officers' fight
			-- task). The nearest threat changes as they die or move on.
			if best ~= sc.k9_target then
				sc.k9_target = best
				sc.k9_at = C.time.now
				call("TASK::TASK_COMBAT_ANIMAL_CHARGE_PED", "h,h,i32,i32->", dog, best, 0, 0)
				C.log_every(sc, 6.0, string.format("k9 unit: the dog is charging a threat %.0f m away", best_d))
			end
		elseif handler ~= nil and C.time.now - (sc.k9_at or -99.0) >= 2.5 then
			sc.k9_target = nil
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
				}, C.CONFIG.director)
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
						-- A man firing right now gets no warning: he goes into the
						-- threat list at once and the combat loop takes over - warning
						-- an active shooter read as the crew standing around.
						local _, firing = call("PED::IS_PED_SHOOTING", "h->b", best)
						if firing == true and sc.threats[best] == nil then
							sc.threats[best] = C.time.now
							-- Not waypoint-only behaviour: an active shooter goes into
							-- the hostile group on a plain call as well, so every crew
							-- and the game's own cops treat him as a hostile from now
							-- on instead of one crew's private task list.
							mark_hostile(best, ped, o :: string)
							sc.warn_escalated = sc.warn_escalated or {}
							sc.warn_escalated[best] = true
						end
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
						if C.time.now - w >= 5.0 and sc.threats[best] == nil then
							sc.threats[best] = C.time.now
							-- An armed man who ignored the warning joins the hostile
							-- group here too: the response to him is now the same
							-- engine path a waypoint assault runs.
							mark_hostile(best, ped, o :: string)
							sc.warn_escalated = sc.warn_escalated or {}
							sc.warn_escalated[best] = true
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
			-- Warn-and-arrest owns the poll only while every armed man here is
			-- still being warned: one escalated shooter must not wait behind a
			-- complying one, or nobody fights him for the whole hands-up show
			-- (the officer loop below takes him right now).
			local escalated_alive = false
			for p, _ in (sc.warn_escalated or {}) do
				if alive(p) then escalated_alive = true break end
			end
			if not escalated_alive then return true end
		end
		if C.time.now - sc.search_from < SEARCH_S then
			if pursuit_poll(u, px, py, pz) then
				u.doing = "chasing in the car"
				return true
			end
			-- The fight was inside this building: the officers outside hold a
			-- perimeter facing it (a real response covers the exits, it does not
			-- walk the street), and only the ones who are already inside search
			-- the building. 20 s after the last contact it goes back to a sweep.
			-- The first officer found inside gives the perimeter its centre, so the
			-- ring also forms when the crew walked in through the search pass rather
			-- than through the fight branch (the log showed "searching inside a
			-- building" with nobody holding the outside).
			if sc.contain == nil or C.time.now - sc.contain.at > 20.0 then
				for _, o in u.crew do
					if alive(o) and inside_entity(o) then
						local ix, iy, iz = position(o)
						if ix ~= nil and iy ~= nil then
							sc.contain = { x = ix, y = iy, z = iz or 0.0, at = C.time.now }
						end
						break
					end
				end
			end
			local contain = sc.contain
			if contain ~= nil and C.time.now - contain.at <= 20.0 then
				contain_poll(u, contain)
				local inside_set: { [string]: boolean } = {}
				for _, o in u.crew do
					if alive(o) and inside_entity(o) then inside_set[o :: string] = true end
				end
				local t_search = C.perf_now()
				if next(inside_set) ~= nil then search_poll(u, px, py, pz, inside_set) end
				C.perf("search", t_search)
				u.doing = "holding the perimeter"
				return true
			end
			local t_search = C.perf_now()
			search_poll(u, px, py, pz)
			C.perf("search", t_search)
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
				if sc.drawn[p] == nil and is_lead(u) then
					C.log_every(sc, 3.0, "police unit: an attacker turned on the officers")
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
			}, C.CONFIG.director)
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
	-- Assault: the targets are ordinary peds who have no reason to treat the
	-- officers as enemies - they stand there or keep strolling while the cops
	-- point guns and shout, and the fight task never turns into a shooting.
	-- Make the nearest targets actually respond: hate relationship with an
	-- officer and a combat task back at that officer (an armed gang member
	-- opens fire, an unarmed one swings), so the officers' fight task has a
	-- real opponent and goes live.
	if u.distraction == true and OPT.assault ~= false and #list > 0
		and (sc.provoke_at == nil or C.time.now - sc.provoke_at >= 2.0) then
		-- One living officer anchors the HATE handoff. The 2 s stamp used to be
		-- taken before looking for one: a poll from a wiped crew (officer_ped
		-- nil, silent skip) consumed the whole window and every other unit's
		-- attempt was cadence-blocked until the next one - which the same dead
		-- crew won again. This session's log holds no "hostile relationship
		-- group ready" line at all, so the suspects never joined the hate group
		-- and each crew fought the crowd on its own task list alone.
		local officer_ped = nil
		for _, o in u.crew do
			if alive(o) then officer_ped = o :: string; break end
		end
		if officer_ped == nil then
			for _, v in C.units_in(u.incident, "police") do
				if v.phase == "out" then
					for _, o in v.crew do
						if alive(o) then officer_ped = o :: string; break end
					end
				end
				if officer_ped ~= nil then break end
			end
		end
		if officer_ped ~= nil and officer_ped ~= ped then
			sc.provoke_at = C.time.now
			for k = 1, math.min(#list, Dir.mark_cap(u.incident ~= nil and u.incident.director or nil)) do
				local p = list[k]
				if p ~= ped and p ~= officer_ped then
					mark_hostile(p, ped, officer_ped)
					local _, c = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, officer_ped)
					if c ~= true then
						call("TASK::TASK_COMBAT_PED", "h,h,u32,i32,i32,i32->", p, officer_ped, 0, 16, -1, 0)
					end
				end
				-- Anyone standing right next to an officer goes into the group
				-- too: the mark_cap closest were picked around the waypoint, and
				-- a rifleman five metres from an entering officer could sit
				-- outside both the group and the threat list - the first wave
				-- walked past him and got shot in the back. Capped per cycle so
				-- a dense crowd cannot blow the tick budget.
				local extra = 0
				for _, o in u.crew do
					if extra >= 6 then break end
					if alive(o) then
						local ox, oy, oz = position(o :: string)
						if ox ~= nil and oy ~= nil then
							for _, p in people_near(ox, oy, oz or pz, 18.0, ped) do
								if extra >= 6 then break end
								if alive(p) and not C.downed(p) and sc.threats[p] == nil
									and p ~= officer_ped and p ~= ped then
									local _, kcop = call("PED::_IS_PED_A_COP", "h->b", p)
									if kcop ~= true then
										mark_hostile(p, ped, officer_ped)
										extra += 1
									end
								end
							end
						end
					end
				end
			end
		end
	end
	-- One officer of a three-man-or-bigger crew holds back to search while the
	-- rest fight: a whole crew fighting leaves nobody to look for the one who
	-- ran off. A two-officer patrol has no spare body, so both fight. Counted
	-- over the officers still standing, so a dead last slot cannot leave the
	-- crew with no searcher at all.
	local live_n = 0
	for _, o in u.crew do
		if alive(o) then live_n += 1 end
	end
	-- One officer of a three-man-or-bigger crew holds back to search while the
	-- rest fight. Sending half the crew to search at a waypoint looked like
	-- progress but produced the opposite: with two searchers out of two, both
	-- read fightTask=7 target=none and walked search spots instead of fighting
	-- (the log's "everyone just wanders"). A searcher is a spare body, not a
	-- replacement for the fight.
	local engage_slots = if live_n >= 3 and #list > 0 then live_n - 1 else live_n
	-- Heavies push (threat flags 16: advance and shoot), a patrol pair holds
	-- cover (0). The two used to be mixed - USE_COVER was on for everyone while
	-- every task asked for "advance and shoot" - so they pulled against each
	-- other and nobody moved up.
	local tflags = threat_flags_for(u.role)
	local searchers: { [string]: boolean } = {}
	local searchers_n = 0
	-- Which threat each officer took this poll, so the unit spreads out
	-- over the crowd instead of all picking the same nearest man.
	sc.taken = {}
	local live_i = 0
	for i, o in u.crew do
		if alive(o) then
			live_i += 1
			local ok = o :: string
			local in_fight = false
			for _, p in list do
				local _, c = call("PED::IS_PED_IN_COMBAT", "h,h->b", ok, p)
				if c == true then in_fight = true; break end
			end
			local self_now = self_target(sc, ok, ped, spx, spy)
			-- Waypoint assault with the hate group live: the officer can hand his
			-- fight to the game's own multi-target combat against that group.
			local hated = false
			local hated_near = nil
			if OPT.assault ~= false and hostiles_ok() and not self_now then
				local hox, hoy = position(ok)
				if hox ~= nil and hoy ~= nil then
					local nd = math.huge
					for _, p in list do
						local tp = list_pos[p]
						if tp ~= nil then
							local d = dist(hox, hoy, tp[1], tp[2])
							if d < nd then nd, hated_near = d, p end
						end
					end
					hated = nd <= HATED_RADIUS
				end
			end
			-- Assault at a building: a target inside a walled yard or behind a
			-- closed gate leaves the officer standing at the wall with a fight
			-- task that never fires (and the target list never empties, so the
			-- unit never started searching either). After a few seconds of that
			-- without being in a fight, send the officer in to search instead:
			-- the search pass walks it to the doors and interior spots, and it
			-- goes back to fighting as soon as it sees someone.
			local stuck_search = false
			if u.distraction == true and OPT.assault ~= false and not self_now and not in_fight and not hated then
				local ok_ts, ts = call("TASK::GET_SCRIPT_TASK_STATUS", "h,u32->i32", ok, FIGHT_TASK)
				local running = ok_ts and type(ts) == "number" and ts <= 2
				local quiet_for = C.time.now - (off_of(sc, ok).shot_at or -99)
				local since_task = C.time.now - (off_of(sc, ok).tasked or -99)
				-- An officer walking in to a target inside a building is busy on
				-- purpose (the combat task cannot open doors): it has no fight
				-- task and fires nothing, which is exactly what the stall rule
				-- looks for. Counting that as a stall sent it off searching, the
				-- search cleared its walk task and it never reached the target.
				local walking_in = C.time.now - (off_of(sc, ok).walk_at or -99) < 6.0
				if not walking_in and ((not running and since_task >= 5.0) or quiet_for >= STALL_S) then
					local rec = off_of(sc, ok)
					rec.stall = rec.stall or C.time.now
					if C.time.now - rec.stall >= 4.0 then stuck_search = true end
				else
					off_of(sc, ok).stall = nil
				end
			else
				off_of(sc, ok).stall = nil
			end
			if self_now then
				task_self_def(sc, ok, ped, tflags)
			elseif (live_i > engage_slots and not in_fight) or stuck_search then
				searchers[ok] = true
				searchers_n += 1
				if not off_of(sc, ok).searcher then
					off_of(sc, ok).searcher = true
					off_of(sc, ok).spot = nil -- turn from the fight to a search spot right away
					if stuck_search then
						-- Drop the stalled combat task so the search walk takes over.
						off_of(sc, ok).target = nil
						off_of(sc, ok).tasked = nil
						call("TASK::CLEAR_PED_TASKS", "h,b->", ok, false)
					end
				end
			elseif hated then
				-- Hand the fight to the game's own multi-target combat against the
				-- hate group: it picks targets, paths (doors included when open) and
				-- keeps fighting on its own, the same engine path the game's own cops
				-- run on. Never restart a live combat task - restarting it is the
				-- aim-and-wait loop this log keeps showing; re-issue only when idle,
				-- with an exponential backoff.
				local rec = off_of(sc, ok)
				local _, fighting = call("PED::IS_PED_IN_COMBAT", "h,h->b", ok, C.EMPTY_HANDLE)
				local ok_a, active = call("TASK::GET_IS_TASK_ACTIVE", "h,i32->b", ok, COMBAT_TASK_ID)
				if fighting == true or (ok_a and active == true) then
					rec.hated_n = nil
					rec.target = nil
				elseif C.time.now - (rec.hated_at or -99.0) >= math.min(2.0 * 2 ^ math.min(rec.hated_n or 0, 3), 15.0) then
					rec.hated_n = math.min((rec.hated_n or 0) + 1, 4)
					rec.hated_at = C.time.now
					rec.target = nil
					rec.tasked = nil
					call("AUDIO::STOP_PED_SPEAKING", "h,b->", ok, true)
					-- Center zero = the task scans around the ped itself; duration
					-- -1 = it runs until no hated target is left in reach.
					call("TASK::TASK_COMBAT_HATED_TARGETS", "h,v3,f32,i32,i32,i32,i32,f32->",
						ok, 0.0, 0.0, 0.0, HATED_RADIUS, -1, 0, 1, 0, -1.0)
					-- The hated task walks itself but will not force a door: ask for
					-- the doors at the officer and at the nearest group member.
					local hox2, hoy2, hoz2 = position(ok)
					if hox2 ~= nil then Doors.request(hox2, hoy2, hoz2 or 0.0, 10.0) end
					local tp = if hated_near ~= nil then list_pos[hated_near] else nil
					if tp ~= nil then Doors.request(tp[1], tp[2], tp[3] or 0.0, 10.0) end
					-- Put the nearest group members into the officer's awareness so
					-- the task has something to work with on its first tick.
					local regs = 0
					for _, p in list do
						if regs >= 6 then break end
						local p2 = list_pos[p]
						if p2 ~= nil and (hox2 == nil or dist(hox2, hoy2 or 0.0, p2[1], p2[2]) <= HATED_RADIUS) then
							call("PED::REGISTER_TARGET", "h,h,b->", ok, p, true)
							regs += 1
						end
					end
				end
			else
				if off_of(sc, ok).searcher then
					off_of(sc, ok).searcher = nil
					off_of(sc, ok).spot = nil
				end
				local ox, oy, oz = position(ok)
				-- Candidates: every threat in reach, nearest first. A target inside a
				-- building only counts when nothing is left outside; an officer already
				-- inside keeps working the inside ones.
				-- Under fire the reach opens up: an officer who is being shot at
				-- answers the shooter out to 120 m instead of keeping to the 70 m he
				-- uses for picking a target out of a crowd. Two triggers: an officer
				-- of this crew was hit (sc.pressed_s), or the sweep saw someone in
				-- combat with an officer of the scene (inc.under_fire) - the shooter
				-- does not have to land a hit first. Inside 70 m nothing changes.
				local shot_at = u.incident ~= nil
					and C.time.now - (u.incident.under_fire or -99.0) <= 6.0
				local reach = if shot_at or (sc.pressed_s or 0.0) > 0.0 then 120.0 else ENGAGE_RANGE
				local cands: { { p: string, d: number, ins: boolean, los: boolean } } = {}
				for _, p in list do
					local tp = list_pos[p]
					if ox ~= nil and oy ~= nil and tp ~= nil then
						local d = dist(ox, oy, tp[1], tp[2])
						local cold = sc.cold ~= nil and (sc.cold[p] or 0.0) > C.time.now
						if d <= reach and not cold then
							table.insert(cands, { p = p, d = d, los = false,
								ins = tp[3] ~= nil and inside_point(tp[1], tp[2], tp[3]) })
						end
					end
				end
				table.sort(cands, function(a: any, b: any): boolean return a.d < b.d end)
				if not inside_entity(ok) then
					local outside: { any } = {}
					for _, c in cands do
						if not c.ins then table.insert(outside, c) end
					end
					if #outside > 0 then cands = outside end
				end
				-- Line of sight decides: a man who can be shot now beats a nearer one
				-- behind a wall. Checked for the nearest four only (one native each; the
				-- log's 39-threat crowd would make a full check expensive).
				for idx = 1, math.min(#cands, 4) do
					local _, los = call("ENTITY::HAS_ENTITY_CLEAR_LOS_TO_ENTITY", "h,h,b,b->b", ok, cands[idx].p, true, true)
					cands[idx].los = los == true
				end
				-- The nearest visible target nobody else in the unit has taken this poll,
				-- then the nearest at all. Spread by distance, not by crew slot: the old
				-- slot order handed a man the second-farthest threat while the shooter in
				-- front of him was left alone.
				local pick = nil
				for _, want_los in { true, false } do
					if pick == nil then
						for _, c in cands do
							if c.los == want_los and sc.taken[c.p] ~= true then pick = c; break end
						end
					end
				end
				if pick == nil and #cands > 0 then pick = cands[1] end
				-- Stickiness: hold the old target while it is still a visible pick within
				-- 8 m of the best one. Swapping every poll re-issues the combat task and
				-- the officer never gets to fire.
				local keep = off_of(sc, ok).target
				if keep ~= nil and pick ~= nil and keep ~= pick.p and sc.threats[keep] ~= nil then
					for _, c in cands do
						if c.p == keep and c.d <= pick.d + 8.0 and c.los == pick.los then
							pick = c
							break
						end
					end
				end
				local best = if pick ~= nil then pick.p else nil
				if best ~= nil then sc.taken[best] = true end
				if best == ped then best = nil end
				if best ~= nil then
					local _, shooting = call("PED::IS_PED_SHOOTING", "h->b", o)
					if shooting == true then off_of(sc, o).shot_at = C.time.now end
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
					-- A ped inside an interior can report its position in the
					-- interior's own space, hundreds of metres from the building
					-- (the log showed "target=169 m inside"): walking to those
					-- coordinates never arrives, and the officer stays on a walk
					-- task with no target for the rest of the call (fightTask=7,
					-- target=none). Walk to the entrance of that interior instead -
					-- nearby_interiors has it in world space - and let the game's
					-- own navigation take the officer through the door.
					local walk_x, walk_y, walk_z = nil, nil, nil
					if inside_t then
						local tid = interior_id_at(tp[1], tp[2], tp[3])
						local spots = nearby_interiors(px, py, pz)
						if tid > 0 then
							for _, sp in spots do
								if sp.id == tid then walk_x, walk_y, walk_z = sp.x, sp.y, sp.z break end
							end
						end
						-- Spread the entry: the door table knows the building's other
						-- doors, so an officer takes the nearest door to himself
						-- instead of queueing at the one probed entrance (the log's
						-- crowd milling at a single doorway before trickling in).
						if walk_x == nil then
							local ds = Doors.near(ox or px, oy or py, (oz or pz), 45.0, 1)
							if #ds > 0 then walk_x, walk_y, walk_z = ds[1].x, ds[1].y, ds[1].z end
						end
						if walk_x == nil and dist(tp[1], tp[2], px, py) <= 45.0 then
							walk_x, walk_y, walk_z = tp[1], tp[2], tp[3]
						elseif walk_x == nil and #spots > 0 then
							-- A ped inside an interior reports its position in the
							-- interior's own space, so interior_id_at() finds nothing and
							-- the match above never fires. The officer was then left with a
							-- combat task on a man he cannot path to and fired at the wall
							-- (the log's "target=38 m inside, shooting=false" for a whole
							-- assault, SWAT and NOOSE included). Go to the nearest
							-- enterable building at the scene instead: the game's own
							-- navigation takes him through the door and the fight resumes
							-- inside.
							local sp = spots[1]
							walk_x, walk_y, walk_z = sp.x, sp.y, sp.z
							if not sc.far_logged then
								sc.far_logged = true
								if is_lead(u) then
									log("police unit: a target is inside an interior whose coordinates do not match a building here - walking to the nearest entrance")
								end
							end
						end
					end
					-- Only a contact team goes through the door: the heavies always,
					-- and the first patrol officer of the crew (a two-man patrol
					-- still has one man going in). The rest hold the perimeter
					-- instead of stacking up in the doorway - the old behaviour sent
					-- every officer of every unit into the same doorway, where they
					-- stood in each other's way while the building was never cleared.
					local first_alive = nil
					for ii, oo in u.crew do
						if alive(oo) then first_alive = ii; break end
					end
					-- Waypoint assault: everybody breaches. Holding a ring around the
					-- building is right for a 911 call where the crew has to contain
					-- while someone else works, but at a marked waypoint it read as the
					-- whole crew standing outside while the shooters walked around
					-- (the log's "not fighting for 20 s" churn: threats dropped before
					-- anyone reached them). Heavies always went in; now a patrol crew
					-- at a waypoint does too.
					local holds_post = inside_t and walk_x ~= nil and not officer_in
						and u.distraction ~= true
						and tflags == 0 and i ~= first_alive and not inside_entity(ok)
					if holds_post then
						sc.contain = { x = walk_x, y = walk_y, z = walk_z, at = C.time.now }
						contain_post(u, ok, sc.contain)
						off_of(sc, ok).target = nil
					elseif walk_x ~= nil and not officer_in
						and (ox == nil or oy == nil or dist(ox, oy, walk_x, walk_y) > 4.0) then
						if C.time.now - (off_of(sc, o).tasked or -99) >= 2.0 then
							off_of(sc, o).tasked = C.time.now
							off_of(sc, o).walk_at = C.time.now -- walking in, not a stalled fight (see stuck_search)
							-- The fight is inside this building: the officers who do not go in
							-- hold a perimeter around it instead of walking the street.
							sc.contain = { x = walk_x, y = walk_y, z = walk_z, at = C.time.now }
							off_of(sc, o).target = nil
							call("AUDIO::STOP_PED_SPEAKING", "h,b->", o, true)
							-- Progress check: a walk that is not closing the distance
							-- (a door the game refused, the wrong side of the wall,
							-- stairs the coordinate task will not take) changes shape
							-- after 4 s - doors requested at the officer's own feet,
							-- and on the second try the target handed over as an
							-- entity, so the game's ped navmesh finds the doorway.
							sc.walk_from = sc.walk_from or {}
							local was = sc.walk_from[o]
							local moved = 999.0
							if was ~= nil and ox ~= nil and oy ~= nil then moved = dist(ox, oy, was.x, was.y) end
							local stalled = was ~= nil and moved < 2.0 and C.time.now - (was.at or 0.0) >= 4.0
							if stalled then
								sc.walk_try = (sc.walk_try or 0) + 1
								sc.walk_from[o] = { x = ox or 0.0, y = oy or 0.0, at = C.time.now }
								Doors.request(ox or walk_x, oy or walk_y, (oz or walk_z) - 1.0, 10.0)
							elseif was == nil then
								sc.walk_from[o] = { x = ox or 0.0, y = oy or 0.0, at = C.time.now }
							end
							if stalled and (sc.walk_try or 0) >= 2 and best ~= nil then
								-- Breach: the walk in stalled twice, so force the doors
								-- right at his feet once more, turn him at the doorway
								-- and send him at the target itself - the game's own
								-- navigation shoulders the door on the way through.
								Doors.request(ox or walk_x, oy or walk_y, (oz or walk_z) - 1.0, 4.0)
								call("TASK::TASK_TURN_PED_TO_FACE_COORD", "h,v3,i32->", o, walk_x, walk_y, walk_z, 1500)
								call("TASK::TASK_GO_TO_ENTITY", "h,h,i32,f32,f32->", o, best, -1, 2.6, 4.0)
							else
								-- Ask for the doors at the doorway that actually blocks
								-- the way in, not the ones the waypoint sweep opened.
								Doors.request(walk_x, walk_y, walk_z - 1.0, 12.0)
								call("TASK::TASK_GO_TO_COORD_ANY_MEANS", "h,v3,f32,h,b,u32,f32->", o, walk_x, walk_y, walk_z, 2.6, EMPTY_HANDLE, false, 0, -1.0)
							end
						end
					else
						sc.walk_try = nil -- he is in (or close enough): next walk-in starts clean
						local ok_ts, ts = call("TASK::GET_SCRIPT_TASK_STATUS", "h,u32->i32", o, FIGHT_TASK)
						local fight_running = ok_ts and type(ts) == "number" and ts <= 2
						local since = C.time.now - (off_of(sc, o).tasked or -99)
						-- Again when: the target changed, no combat task is running,
						-- or the running one stalled (nothing fired for STALL_S).
						-- Never re-issue a running task on the same target: that
						-- restarts it and the AI never gets to aim and fire (the
						-- trainer's fighter tick does the same check with task 21).
						local rec = off_of(sc, o)
						local quiet = C.time.now - (rec.shot_at or -99)
						local stalled = since >= STALL_S and quiet >= STALL_S
						local retarget = rec.target ~= best
						-- The counter only clears when he actually fires (or the target
						-- changes): re-issuing the task resets `since`, so counting the
						-- "stalled" window itself would never reach two.
						if retarget or quiet < STALL_S then rec.stall_n = nil end
						local stalled_now = fight_running and stalled and since >= RETARGET_S
						if stalled_now then rec.stall_n = (rec.stall_n or 0) + 1 end
						if stalled_now and (rec.stall_n or 0) >= 2 then
							-- Two fight tasks on the same man and no shot: he is behind a
							-- wall, or reported in interior coordinates the task cannot
							-- path to. Re-issuing it every RETARGET_S was the loop that
							-- left the crew standing at the wall ("fightTask=1
							-- shooting=false target=226 m inside", zero shots in a whole
							-- run). Cool him off, hand the officer to the search: a
							-- searcher walks the building and finds him for real.
							sc.cold = sc.cold or {}
							local kept = 0
							for k, until_at in sc.cold do
								if until_at <= C.time.now then sc.cold[k] = nil else kept += 1 end
							end
							if kept > 32 then sc.cold = {} end
							sc.cold[best] = C.time.now + COLD_S
							rec.target = nil
							rec.tasked = nil
							rec.stall_n = nil
							rec.searcher = true
							rec.spot = nil
							searchers[ok] = true
							searchers_n += 1
							call("TASK::CLEAR_PED_TASKS", "h,b->", ok, false)
						elseif stalled_now then
							-- First stall: a fight task that has not fired for RETARGET_S
							-- with the man in front is the "aim at the wall and wait" the
							-- log shows for the whole crew, SWAT and NOOSE included. Walk
							-- at him for a couple of seconds instead; the next poll
							-- re-issues the fight task from closer, where it does fire.
							rec.tasked = C.time.now
							rec.target = best
							call("TASK::TASK_GO_TO_ENTITY", "h,h,i32,f32,f32->", o, best, 6000, 2.6, 2.0)
						elseif retarget or (not fight_running and since >= ENGAGE_AGAIN_S) then
							rec.tasked = C.time.now
							rec.target = best
							call("AUDIO::STOP_PED_SPEAKING", "h,b->", o, true)
							-- Native combat task handles cover, firing and closing in.
							-- Advance is no longer a 15 m privilege: a crew under fire (an officer
							-- hit, or someone seen in combat with the scene) pushes from any
							-- distance, and so does an officer whose target sits inside a building
							-- (he has to walk in anyway). Holding back outside that circle was the
							-- passive stand this session's log keeps showing.
							local pressing = (sc.pressed_s or 0.0) > 0.0
								or (u.incident ~= nil and C.time.now - (u.incident.under_fire or -99.0) <= 6.0)
							local tf = if tflags == 0 and pick ~= nil
								and (pick.d <= 30.0 or pressing or inside_t) then COMBAT_THREAT else tflags
							call("TASK::TASK_COMBAT_PED", "h,h,u32,i32,i32,i32->", o, best, COMBAT_FLAGS, tf, COMBAT_DURATION, 0)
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
				task_self_def(sc, o :: string, ped, threat_flags_for(u.role))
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
					local _, damaged = call("ENTITY::HAS_ENTITY_BEEN_DAMAGED_BY_ENTITY", "h,h,b,b->b", victim, v, false, false)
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
			local _, damaged = call("ENTITY::HAS_ENTITY_BEEN_DAMAGED_BY_ENTITY", "h,h,b,b->b", victim, v, false, false)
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
			local _, hurt_you = call("ENTITY::HAS_ENTITY_BEEN_DAMAGED_BY_ENTITY", "h,h,b,b->b", ped, p, false, false)
			if hurt_you == true then
				melee_fight.last_hit = now
				-- "has been damaged by" stays true until it is cleared, so read
				-- it as "hit since the last poll": clear the player's record
				-- after every hit, or one punch would keep the fight alive.
				call("ENTITY::CLEAR_ENTITY_LAST_DAMAGE_ENTITY", "h->", ped)
			end
		end
	end
	if melee_fight == nil and not player_armed and in_veh ~= true then
		for _, p in people_near(px, py, pz, 15.0, ped) do
			if alive(p) and p ~= ped then
				local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
				if cop ~= true then
					local _, gun = call("WEAPON::IS_PED_ARMED", "h,i32->b", p, GUN_FLAG)
					local _, shooting = call("PED::IS_PED_SHOOTING", "h->b", p)
					local _, hurt_you = call("ENTITY::HAS_ENTITY_BEEN_DAMAGED_BY_ENTITY", "h,h,b,b->b", ped, p, false, false)
					if hurt_you == true then call("ENTITY::CLEAR_ENTITY_LAST_DAMAGE_ENTITY", "h->", ped) end
					local _, you_hurt = call("ENTITY::HAS_ENTITY_BEEN_DAMAGED_BY_ENTITY", "h,h,b,b->b", p, ped, false, false)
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

-- Mutual aid: a police crew whose own call has nothing to do is sent to a
-- fight another scene is in. The target is the nearest ped some scan has
-- marked hot (police_scan.HOT); the caller only moves u.site, so the normal
-- drive, arrival and scene-start code takes the crew there - nothing here
-- spawns a unit or issues a task of its own.
local AID_M = 200.0      -- how far a fight still counts as next door
local AID_MIN_M = 40.0   -- closer than this the crew is already in it
local AID_AGAIN_S = 25.0 -- do not chase the same fight twice in a row

function P.aid_target(u: any, px: number, py: number, pz: number): { number }?
	if u.distraction == true or u.foot == true or u.boat == true
		or u.role == "air" or u.role == "tank" or u.role == "boat" then return nil end
	local inc = u.incident
	if inc ~= nil and next(inc.hot) ~= nil then return nil end -- its own call is live
	if C.time.now - (u.aid_at or -99.0) < AID_AGAIN_S then return nil end
	local best, best_d = nil, AID_M
	for p, at in Scan.HOT do
		if C.time.now - at <= THREAT_COOL_S then
			local x, y, z = position(p)
			if x ~= nil and y ~= nil then
				local d = dist(x, y, px, py)
				if d > AID_MIN_M and d < best_d then best, best_d = { x, y, z or pz }, d end
			end
		end
	end
	return best
end

-- A passer-by near an armed stranger on the street calls 911 after a moment.
function P.bystander_tick(ped: string, px: number, py: number, pz: number)
	-- Setting: bystander reports off means only calls you make bring units out.
	if not OPT.bystander then return end
	local wanted_now = wanted_state(ped)
	local mf = melee_tick(ped, px, py, pz, wanted_now)
	local now = C.time.now
	-- A crew already on scene only reacts to armed targets, so it cannot see
	-- someone beating the player up; that one report is never silenced below.
	local melee_urgent = mf ~= nil and mf.called ~= true and mf.baseline == 0
		and now - mf.start >= 2.5 and (wanted_now == 0 or mf.cleared_at ~= nil)
	-- A police scene close to the player handles its own bystander reports;
	-- a scene in another area does not silence reports where the player is.
	-- A unit with no scene anchor is measured at its own position: falling back
	-- to the player's position made that distance 0, which silenced every
	-- report on the map for as long as any unit existed.
	if not melee_urgent then
		for _, v in C.units_in(nil, "police") do
			if v.phase ~= "gone" then
				local ax = if v.site ~= nil then v.site.x else v.x
				local ay = if v.site ~= nil then v.site.y else v.y
				if ax ~= nil and ay ~= nil and (ax ~= 0.0 or ay ~= 0.0) and dist(ax, ay, px, py) <= 300.0 then return end
			end
		end
	end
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
P.mark_given = Ctx.mark_given
P.search_poll = search_poll
P.tank_poll = tank_poll
P.air_poll = air_poll
P.heli_task = Sup.heli_task
P.air_leave = Sup.air_leave
return P
