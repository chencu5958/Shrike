-- Shrike director: scene-level response pacing, in the spirit of a co-op
-- "director system": instead of fixed heat thresholds and a fixed pool
-- of four vehicles / two heavy waves, it reads how heavy the fight actually is
-- (live shooters, firepower, officers down or pinned) and sizes the response
-- to it - how many patrol cars and heavy vans a scene deserves, how fast the
-- waves come, when air and the tank are worth it, and when to stop feeding
-- officers in and regroup after a wipe.
--
-- Pure logic, no natives: police.luau builds the snapshot and sends the units
-- the returned plan asks for, so the whole policy is testable on its own.

local Director = {}

local CONFIG = {
	-- Ground vehicles the director is willing to put on one scene. This is
	-- also the practical ceiling for the game and the mod runtime (each unit
	-- polls every tick and the game refuses new cars when its near-player car
	-- limit is full), so it is a budget, not a target: a scene only reaches it
	-- when the enemy group is big enough.
	max_ground = 12,
	-- Patrol cars: at least patrol_base, one per shooters_per_patrol shooters,
	-- never more than patrol_max.
	patrol_base = 2,
	patrol_max = 8,
	shooters_per_patrol = 2,
	-- Heavy vans (SWAT/NOOSE): heavy_target is how many should be on the scene
	-- at once - one per heavy_per_shooters live shooters, at least one at SWAT
	-- pressure and two at NOOSE pressure, never more than heavy_max at once.
	-- Dead vans are replaced while the fight is still big, up to
	-- heavy_total_max per scene.
	heavy_per_shooters = 6,
	heavy_max = 6,
	heavy_total_max = 16,
	-- Heavy units only go in when there are at least this many shooters (or
	-- the pressure reaches the SWAT threshold): one or two armed people are a
	-- patrol matter, not a SWAT/NOOSE call.
	heavy_min_shooters = 3,
	-- Pressure: shooters * 2 + arms * 3 + down * 3 + hurt + heat / 20, smoothed.
	pressure_backup = 12.0, -- tier 2 (backup) starts here
	pressure_swat = 20.0,
	pressure_noose = 48.0,
	air_pressure = 32.0,
	tank_pressure = 80.0,
	-- NOOSE instead of SWAT: a large group, NOOSE pressure, or rifles and
	-- heavier on average (weapon heat: pistols 0.2, SMGs 0.7, shotguns 0.8,
	-- rifles 1.4, heavy 2.4). The old test compared the sum of weapon heat
	-- with 4.0, so any six-man group with ordinary guns went straight to NOOSE.
	arms_noose_per_shooter = 1.2,
	shooters_noose = 8,
	-- Air support: one helicopter per shooters_per_air shooters, at most
	-- air_max on a scene, this far apart.
	shooters_per_air = 10,
	air_max = 3,
	air_gap_s = 45.0,
	-- Tank: one, only after a heavy wave has gone in.
	tank_max = 1,
	-- Wave pacing.
	wave_gap_s = 10.0, -- between heavy waves while the fight is still on
	backup_every_s = 20.0, -- between patrol replacements
	-- John Wick mode (BETA, default off): infantry-only CQB. No air, no tank;
	-- SWAT/NOOSE waves come faster and heavier (heavy target +2 up to
	-- john_wick_heavy_max, wave gap 3 s, two vans per wave, regroup 6 s,
	-- ground budget 14, no patrol replacements: the slots go to SWAT/NOOSE).
	john_wick_wave_gap_s = 3.0,
	john_wick_regroup_s = 6.0,
	john_wick_heavy_bonus = 2,
	john_wick_heavy_max = 8,
	john_wick_heavy_batch = 2,
	john_wick_max_ground = 14,
	john_wick_heavy_total_max = 24,
	-- Wipe: when the officers on scene drop to wipe_cops (from at least
	-- wipe_from), the director holds everything for regroup_s so the next
	-- wave arrives together instead of trickling in two at a time.
	wipe_from = 4,
	wipe_cops = 2,
	regroup_s = 18.0,
	-- Threat marking: how many people around an alert are treated as hostile
	-- at once (more shooters, more marks; capped for the tick budget).
	mark_base = 6,
	mark_per_pressure = 8.0,
	mark_max = 24,
}

Director.CONFIG = CONFIG

type Plan = {
	hold: boolean,
	hold_reason: string?,
	heavy: boolean,
	heavy_count: number?,
	heavy_role: string?,
	wave: number?,
	heavy_target: number?,
	heavy_alive: number?,
	patrol: boolean,
	air: boolean,
	tank: boolean,
	pressure: number,
	event: string?,
}

type Snapshot = {
	now: number,
	dt: number?,
	shooters: number?,
	arms: number?,
	down: number?,
	hurt: number?,
	med_down: number?,
	med_hurt: number?,
	heat: number?,
	cops: number?,
	patrol_cars: number?,
	heavy_cars: number?,
	dead_heavies: number?,
	ground: number?,
	air_cars: number?,
	fleeing: number?,
	tank_ok: boolean?,
	john_wick: boolean?,
}

local function new_state()
	return {
		pressure = 0.0,
		peak = 0.0,
		waves = 0,
		wave_no = 0,
		air_sent = 0,
		tank_sent = 0,
		last_heavy_at = -99.0,
		last_patrol_at = -99.0,
		last_air_at = -99.0,
		regroup_until = -99.0,
		regrouped = 0,
		last_cops = nil,
	}
end

function Director.new()
	return new_state()
end

function Director.reset(state)
	table.clear(state)
	for k, v in new_state() do state[k] = v end
end

-- Response tier for the phone panel: 0 quiet, 1 patrol, 2 backup, 3 SWAT,
-- 4 NOOSE, 5 all in. Driven by the same pressure the director escalates on,
-- so what the panel shows is the response the scene actually gets.
function Director.tier(state): (number, string)
	local p = if state ~= nil then state.pressure or 0.0 else 0.0
	if p < 1.0 then return 0, "QUIET" end
	if p < CONFIG.pressure_backup then return 1, "PATROL" end
	if p < CONFIG.pressure_swat then return 2, "BACKUP" end
	if p < CONFIG.pressure_noose then return 3, "SWAT" end
	if p < CONFIG.tank_pressure then return 4, "NOOSE" end
	return 5, "ALL IN"
end

-- How many people around an alert this scene may mark hostile right now.
function Director.mark_cap(state): number
	local pressure = if state ~= nil then state.pressure or 0.0 else 0.0
	return math.clamp(math.floor(CONFIG.mark_base + pressure / CONFIG.mark_per_pressure), CONFIG.mark_base, CONFIG.mark_max)
end

-- One decision for the scene. Called by the scene's lead on every poll.
-- cfg is passed in by the caller when it has one (core.CONFIG.director, or the
-- Rust Core's DirectorConfig); CONFIG is the default so every existing call works.
function Director.step(state, s: Snapshot, cfg_in): Plan
	local cfg = cfg_in or CONFIG
	local now = s.now
	local jw = s.john_wick == true
	local max_ground = if jw then cfg.john_wick_max_ground else cfg.max_ground
	local wave_gap = if jw then cfg.john_wick_wave_gap_s else cfg.wave_gap_s
	local shooters = s.shooters or 0
	local arms = s.arms or 0.0
	local heat = s.heat or 0.0
	local down = s.down or 0
	local hurt = s.hurt or 0
	local med_down = s.med_down or 0
	local med_hurt = s.med_hurt or 0
	local cops = s.cops or 0
	local patrol_cars = s.patrol_cars or 0
	local dead_heavies = s.dead_heavies or 0
	local ground = s.ground or 0

	-- Pressure: how hard the fight is right now, smoothed (rises fast, cools
	-- slowly) so one quiet moment does not drop the response and one burst of
	-- fire does not instantly empty the whole pool.
	-- Medics or firefighters down is the heaviest single item: one dead
	-- paramedic outweighs a downed officer (6.0 vs 3.0 per person).
	local p_now = shooters * 2.0 + arms * 3.0 + down * 3.0 + hurt * 1.0
		+ med_down * 6.0 + med_hurt * 2.0 + heat / 20.0
	if shooters == 0 then p_now = 0.0 end
	local dt = s.dt or 0.5
	local k = if p_now > state.pressure then math.min(1.0, dt * 6.0) else math.min(1.0, dt * 0.5)
	state.pressure += (p_now - state.pressure) * k
	if state.pressure < 0.01 then state.pressure = 0.0 end
	state.peak = math.max(state.peak or 0.0, state.pressure)

	local plan: Plan = { hold = false, heavy = false, patrol = false, air = false, tank = false, pressure = state.pressure }

	-- Wipe: the officers on scene are gone while the fight is still on. Hold
	-- the next wave for regroup_s so it goes in as one group.
	local regroup_time = if jw then cfg.john_wick_regroup_s else cfg.regroup_s
	if state.last_cops ~= nil and state.last_cops >= cfg.wipe_from and cops <= cfg.wipe_cops
		and state.pressure >= cfg.pressure_swat and now >= state.regroup_until then
		state.regroup_until = now + regroup_time
		state.regrouped = (state.regrouped or 0) + 1
		state.last_heavy_at = -99.0
		state.last_patrol_at = -99.0
		plan.event = string.format("director: officers wiped (%d left) - holding %d s to regroup", cops, math.floor(regroup_time))
	end
	state.last_cops = cops
	if now < state.regroup_until then
		plan.hold = true
		plan.hold_reason = "regrouping"
		return plan
	end
	-- Nobody left to fight: the pressure cools down on its own, but no more
	-- units are sent at a scene whose threats are already gone. Suspects that
	-- fled are the exception: the director keeps the chase alive by splitting
	-- off what is needed instead of closing the scene - one helicopter to
	-- track them from the air if none is up, and one patrol car if fewer than
	-- two ground units remain, spaced by the normal gaps.
	if shooters == 0 then
		local fleeing = s.fleeing or 0
		if fleeing > 0 then
			if not jw and (s.air_cars or 0) == 0 and state.air_sent < cfg.air_max and now - state.last_air_at >= cfg.air_gap_s then
				plan.air = true
				state.air_sent += 1
				state.last_air_at = now
				plan.event = "director: suspects fleeing - air support sent to track them"
			elseif ground < 2 and patrol_cars < 2 and now - state.last_patrol_at >= cfg.backup_every_s then
				plan.patrol = true
				state.last_patrol_at = now
				plan.event = "director: suspects fleeing - a patrol car sent after them"
			end
		end
		return plan
	end

	-- What the threat side deserves. heavy_target is the number of vans on
	-- scene at once (not a lifetime cap): as long as the fight is still big,
	-- a wiped van is replaced, up to heavy_total_max vans for the whole scene.
	local active_heavy = math.max(0, (s.heavy_cars or 0) - dead_heavies)
	local heavy_target = 0
	if shooters > 0 and (state.pressure >= cfg.pressure_swat or shooters >= cfg.heavy_min_shooters) then
		heavy_target = math.clamp(math.ceil(shooters / cfg.heavy_per_shooters), 1, cfg.heavy_max)
	end
	if state.pressure >= cfg.pressure_noose and heavy_target < 2 and shooters > 0 then heavy_target = 2 end
	-- John Wick mode: a fight that already qualifies for heavy units gets +2 vans
	-- and faster double waves. A lone suspect (below the heavy threshold) still
	-- stays a patrol matter.
	if jw and heavy_target > 0 then
		heavy_target = math.clamp(heavy_target + cfg.john_wick_heavy_bonus, 1, cfg.john_wick_heavy_max)
	end
	local patrol_target = math.clamp(math.ceil(shooters / cfg.shooters_per_patrol) + 1, cfg.patrol_base, cfg.patrol_max)
	-- Heavy vans get their ground slots first; patrols fill what is left.
	-- John Wick mode sends no patrol replacements: every slot goes to SWAT/NOOSE.
	local patrol_desired = if jw then 0
		else math.clamp(math.min(patrol_target, max_ground - heavy_target), cfg.patrol_base, cfg.patrol_max)
	plan.heavy_target = heavy_target
	plan.heavy_alive = active_heavy

	-- Heavy wave: wave_gap_s apart, while fewer vans than the target are on
	-- scene; a dead van frees its slot at once (dead_heavies is already out of
	-- ground). John Wick mode sends up to john_wick_heavy_batch vans together
	-- (two vans = eight officers at once) instead of one at a time.
	local total_cap = if jw then cfg.john_wick_heavy_total_max else cfg.heavy_total_max
	if active_heavy < heavy_target and state.waves < total_cap and ground < max_ground
		and now - state.last_heavy_at >= wave_gap then
		local batch = 1
		if jw then
			batch = math.clamp(math.min(cfg.john_wick_heavy_batch, heavy_target - active_heavy,
				max_ground - ground, total_cap - state.waves), 1, cfg.john_wick_heavy_batch)
		end
		plan.heavy = true
		plan.heavy_count = batch
		state.waves += batch -- total vans sent (heavy_total_max cap)
		state.wave_no = (state.wave_no or 0) + 1
		state.last_heavy_at = now
		plan.wave = state.wave_no
		plan.heavy_role = if (shooters >= cfg.shooters_noose or state.pressure >= cfg.pressure_noose
				or (shooters > 0 and arms / shooters >= cfg.arms_noose_per_shooter))
			then "noose" else "swat"
		-- A heavy wave is a good moment to top up the patrol cars too.
		state.last_patrol_at = -99.0
	end

	-- Patrol replacements: keep patrol_desired cars on scene, backup_every_s apart.
	if patrol_cars < patrol_desired and ground < max_ground and now - state.last_patrol_at >= cfg.backup_every_s then
		plan.patrol = true
		state.last_patrol_at = now
	end

	-- Air support: scales with the group (one helicopter per 10 shooters, at
	-- most air_max), only once a heavy wave has gone in and the pressure holds.
	local air_target = math.clamp(math.ceil(shooters / cfg.shooters_per_air), 0, cfg.air_max)
	if not jw and state.pressure >= cfg.air_pressure and state.waves >= 1 and state.air_sent < air_target
		and now - state.last_air_at >= cfg.air_gap_s then
		plan.air = true
		state.air_sent += 1
		state.last_air_at = now
	end

	-- Tank: only after a heavy wave has gone in, when the fight is really heavy.
	-- John Wick mode never calls the tank (infantry only).
	if not jw and s.tank_ok == true and state.pressure >= cfg.tank_pressure and state.tank_sent < cfg.tank_max
		and state.waves >= 1 and (shooters >= 3 or arms >= 3.5 or down >= 2) then
		plan.tank = true
		state.tank_sent += 1
	end

	return plan
end

return Director
