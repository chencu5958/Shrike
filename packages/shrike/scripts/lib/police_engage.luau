local E = {}
-- Engagement: turning an officer on the player, the combat task that is
-- re-issued to keep it going, and the hostile relationship group used by the
-- waypoint assault. Split out of police.luau (DESIGN.md, section 9).
local C = require("@/core")
local call = C.call
local log = C.log
local position = C.position
local dist = C.dist

local function self_target(sc: any, o: string, ped: string, px: number, py: number): boolean
	if sc.player_assault ~= true then return false end
	-- Dispatch call: only turn on the player while he outguns (or matches) the
	-- other people in the fight; if the other shooters carry more firepower the
	-- crew finishes them first, then deals with the player.
	if sc.player_ok ~= true then return false end
	local fresh = C.time.now - (sc.player_attacked_at or -99) <= 4.0
	-- Wanted only matters while he is still the one shooting: a wanted player
	-- who stopped is not chased past the crowd that is actually firing.
	local chasing = (sc.player_wanted or 0) > 0 and fresh
	if not fresh then return false end
	local ox, oy = position(o)
	if ox == nil or oy == nil then return false end
	local d = dist(ox, oy, px, py)
	sc.self_task = sc.self_task or {}
	local drop = if chasing then 75.0 else 40.0
	if d > drop then
		if sc.self_task[o] ~= nil then
			sc.self_task[o] = nil
			if sc.off ~= nil and sc.off[o] ~= nil then sc.off[o].tasked = nil end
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

local function task_self_def(sc: any, o: string, ped: string, flags: number?)
	sc.self_task = sc.self_task or {}
	if C.time.now - (sc.self_task[o] or -99) < 1.5 then return end
	if not sc.self_logged then
		sc.self_logged = true
		log("police unit: the player is flagged as attacking the officers, defending against the player")
	end
	sc.self_task[o] = C.time.now
	call("AUDIO::STOP_PED_SPEAKING", "h,b->", o, true)
	call("TASK::TASK_COMBAT_PED", "h,h,u32,i32,i32,i32->", o, ped, COMBAT_FLAGS, flags or COMBAT_THREAT, COMBAT_DURATION, 0)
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

-- Whether the hostile relationship group came up: the waypoint officers hand
-- their fight to the group only when it is real, otherwise the per-target
-- loop keeps running for them.
local function hostiles_ok(): boolean
	return hostile_ready and hostile_ok
end

E.self_target = self_target
E.hostiles_ok = hostiles_ok
E.task_self_def = task_self_def
E.mark_hostile = mark_hostile
E.FIGHT_TASK = FIGHT_TASK
E.COMBAT_FLAGS = COMBAT_FLAGS
E.COMBAT_THREAT = COMBAT_THREAT
E.COMBAT_DURATION = COMBAT_DURATION
return E
