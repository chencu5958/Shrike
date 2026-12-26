local S = {}
-- Support units and off-scene calls: the tank, the helicopter and the ambulance
-- / fire requests the scene makes. Split out of police.luau so the ground
-- response and the support stay separate files (DESIGN.md, section 9).
local C = require("@/core")
local M = require("@/dispatch")
local Ctx = require("@/police_ctx")
local call = C.call
local log = C.log
local valid = C.valid
local alive = C.alive
local me = C.me
local position = C.position
local dist = C.dist
local near = C.near
local people_near = C.people_near
local health = C.health
local fires_at = C.fires_at
local units = C.units
local OPT = C.OPT
local EMPTY_HANDLE = C.EMPTY_HANDLE
local SEARCH_S = C.SEARCH_S
local QUIET_AFTER_S = C.QUIET_AFTER_S
local THREAT_COOL_S = C.THREAT_COOL_S
local is_lead = Ctx.is_lead
local push_lead = Ctx.push_lead
local inside_point = Ctx.inside_point
local leads_of = Ctx.leads_of
C.need("police_support", Ctx, "inside_point", "is_lead", "leads_of", "push_lead")
C.need("police_support", M, "send_key")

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

local function air_leave(u: any)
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

S.tank_poll = tank_poll
S.air_poll = air_poll
S.heli_task = heli_task
S.air_leave = air_leave
S.auto_support = auto_support
return S
