local T = {}
-- Shrike tow truck: target selection, hook or fixed carry, impound delivery and the Tow Truck contact job.
local C = require("@/core")
local D = require("@/data")
local M = require("@/dispatch")
local F = require("@/fire_ems")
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
local TOW_SVC = D.TOW_SVC
local TOWTRUCK = D.TOWTRUCK
local MEDICS = D.MEDICS
local MECHANIC = D.MECHANIC

----------------------------------------------------------------------------
-- The tow truck: it pulls up in front of the car, the driver hooks it up
-- (the game's own tow truck hook) and tows it away to the area's impound lot.
----------------------------------------------------------------------------

local your_car: string? = nil -- the last car you were in
local TOWK = {
	find_m = 60.0, -- your car within this of you (where you called from)
	wreck_m = 30.0, -- else the nearest wreck within this
	ahead_m = 6.8, -- the truck's middle this far in front of the car's
	snap_m = 14.0, -- the truck stopped within this of its place: put on it
	park_s = 25.0, -- within 40 m and not there by then: put on its place
	hook_s = 4.0, -- the driver at the car's front this long
	out_s = 60.0, -- you this long in the car: it leaves without it
	gone_m = 250.0, -- the truck this far from you: the car is let go and it's done
	tow_v = 11.0, -- m/s to the lot with a car on the hook (16 lost it after ~150 m, live 2026-12-19)
	-- Its kit's presets (Kerosene's list), the impound lots' own first: the game's
	-- tow trucks at the Vice City, Hamlet and Key Lento lots have Truck Bed 16
	-- (FFBA5E01, 471963A4; help me census 2026-12-19); one made bare has Truck Bed
	-- 2 and the game did not call it a tow truck (live 2026-12-19). Until the game
	-- does, the next preset is put on.
	presets = { 0xFFBA5E01, 0x471963A4, 0xC9BD063C, 0xA2B88B4D, 0x0BC580F5, 0x61F6022A, 0xACB622E5,
		0x938581E5, 0x13391A09, 0x41E1775D, 0xA2D2ECC9, 0x7CA87402, 0x689467FE },
	contact = nil :: number?, -- the Tow Truck contact
	next_try = 0.0,
	-- The game's hook takes the car for the hook-up (it looks right), but twice
	-- live it let go 150-190 m into the drive: for the drive it's fixed behind.
	fix_for_drive = true,
	fix = nil :: any,
}
-- The car fixed behind the truck, level with it: its middle ahead_m behind the
-- truck's, at the height difference the two had on the ground (t.dz).
TOWK.fix = function(t: any, car: string, truck: string): boolean
	return (call("ENTITY::ATTACH_ENTITY_TO_ENTITY", "h,h,i32,v3,v3,b,b,b,b,i32->", car, truck, -1,
		0.0, -TOWK.ahead_m, t.dz or 0.0, 0.0, 0.0, 0.0, false, false, false, false, 2))
end
-- The police impound lots (the game's map points), the nearest one it goes to.
local IMPOUND = {
	{ -2546.4, 7919.4, 26.1 }, { -2888.3, 4299.7, 24.3 }, { -7095.4, 248.7, 7.4 }, { -2678.0, -3583.6, 8.0 },
	{ -2779.9, -6201.7, 3.4 }, { -6246.4, 3168.4, 6.7 }, { 1417.5, 2569.4, 2.6 }, { 1464.0, 381.6, 2.8 },
	{ -1253.7, -1382.9, 3.0 }, { -743.0, 719.2, 6.2 }, { 146.1, 4096.9, 4.8 },
}

local function unit_car(v: string): boolean
	for _, u in units do
		if u.car == v then return true end
	end
	return false
end

local function in_car(ped: string, car: string): boolean
	local ok, inside = call("PED::IS_PED_IN_ANY_VEHICLE", "h,b,b,b->b", ped, false, true, false)
	if not (ok and inside == true) then return false end
	local ok_c, c = call("PED::GET_VEHICLE_PED_IS_USING", "h,b->h", ped, false)
	return ok_c and c == car
end

local function watch_your_car(ped: string)
	local ok, inside = call("PED::IS_PED_IN_ANY_VEHICLE", "h,b,b,b->b", ped, false, true, false)
	if ok and inside == true then
		local ok_c, c = call("PED::GET_VEHICLE_PED_IS_USING", "h,b->h", ped, false)
		if ok_c and valid(c) and not unit_car(c) then your_car = c end
	end
end

-- A car the truck can take: no one driving it, not one of the units', standing still.
local function towable(v: string): boolean
	if not valid(v) or unit_car(v) then return false end
	local _, mission = call("ENTITY::IS_ENTITY_A_MISSION_ENTITY", "h->b", v)
	if mission == true and v ~= your_car then return false end
	local ok_d, driver = call("VEHICLE::GET_PED_IN_VEHICLE_SEAT", "h,i32->h", v, -1)
	if ok_d and valid(driver) and alive(driver) then
		local p = me()
		if driver ~= p then return false end -- you in your own car: it waits for you to get out
	end
	local _, speed = call("ENTITY::GET_ENTITY_SPEED", "h->f32", v)
	return not (type(speed) == "number" and speed > 1.0)
end

local function wrecked(v: string): boolean
	local _, drivable = call("VEHICLE::IS_VEHICLE_DRIVEABLE", "h,b,b->b", v, false, false)
	if drivable == false then return true end
	local _, engine = call("VEHICLE::GET_VEHICLE_ENGINE_HEALTH", "h->f32", v)
	return type(engine) == "number" and engine < 400
end

-- Your car (if it's near), else the nearest wreck near you.
local function tow_target(px: number, py: number, pz: number): (string?, string)
	local car = your_car
	if car ~= nil and valid(car) then
		local x, y = position(car)
		if x ~= nil and y ~= nil and dist(x, y, px, py) <= TOWK.find_m and towable(car) then
			return car, "your car"
		end
	end
	local best, best_d = nil, math.huge
	for v, model in near(VEHICLES, px, py, pz, TOWK.wreck_m) do
		if model ~= string.upper(TOWTRUCK) and towable(v) and wrecked(v) then
			local x, y = position(v)
			if x ~= nil and y ~= nil and dist(x, y, px, py) < best_d then best, best_d = v, dist(x, y, px, py) end
		end
	end
	if best ~= nil then return best, "a wreck" end
	return nil, "nothing"
end

-- Where the truck stands to take the car: in front of it, facing its way.
local function tow_place(car: string): (number?, number?, number?, number?)
	local x, y, z = position(car)
	local ok, h = call("ENTITY::GET_ENTITY_HEADING", "h->f32", car)
	if x == nil or y == nil or z == nil or not ok or type(h) ~= "number" then return nil, nil, nil, nil end
	return x - math.sin(h) * TOWK.ahead_m, y + math.cos(h) * TOWK.ahead_m, z, h
end

local function tow_attached(truck: string, car: string): boolean
	local ok, on = call("VEHICLE::IS_VEHICLE_ATTACHED_TO_TOW_TRUCK", "h,h->b", truck, car)
	return ok and on == true
end

-- Every tow ends here. The car comes off the hook (or off the truck's back)
-- first: a truck that left the world with a car still on its hook crashed the
-- game (live 2026-12-19, the hooked pair left 4 km behind).
local function tow_finish(u: Unit, why: string)
	local t = u.tow
	if t ~= nil and t.stage == "hook" and valid(u.crew[1]) then F.stand_up(u.crew[1]) end
	if t ~= nil and not t.released and not t.dropped and (t.hooked or t.fixed) then
		t.released = true
		local car, truck = t.car, u.car
		if valid(car) then
			if t.hooked and valid(truck) then
				call("VEHICLE::DETACH_VEHICLE_FROM_TOW_TRUCK", "h,h->", truck, car)
			else
				call("ENTITY::DETACH_ENTITY", "h,b,b->", car, false, false)
			end
			log("tow: the car is let go")
		end
	end
	if u.phase ~= "gone" then M.finish(u, why) end
end

-- The tow truck's job, from when its driver is in (phase "drive") until it's gone.
local function tow_poll(u: Unit, ped: string, px: number, py: number, pz: number)
	local t = u.tow
	local truck, driver = u.car, u.crew[1]
	if not valid(truck) or not alive(driver) then tow_finish(u, "lost on the way"); return end
	local tx, ty, tz = position(truck :: string)
	if tx == nil or ty == nil or tz == nil then return end
	if (t.hooked or t.fixed) and dist(tx, ty, px, py) >= TOWK.gone_m then
		tow_finish(u, if t.hooked then "towed it away" else "towed it away (fixed behind)") -- you went far (or it did)
		return
	end
	if t.stage == "drive" and t.is_tow == nil then
		-- Does the game call it a tow truck (its hook part)? Else the next preset.
		local _, is_tow = call("VEHICLE::_VEHICLE_IS_TOW_TRUCK", "h->b", truck)
		t.pi = t.pi or 1
		if is_tow == true then
			t.is_tow = true
			log(string.format("tow: the game calls the truck a tow truck (preset %08X)", TOWK.presets[t.pi]))
		elseif t.pi < #TOWK.presets then
			t.pi += 1
			call("VEHICLE::_APPLY_VEHICLE_PRESET_BY_HASH", "h,u32->", truck, TOWK.presets[t.pi])
		else
			t.is_tow = false
			log("tow: the game calls the truck a tow truck with none of its presets")
		end
	end
	if t.stage == "drive" then
		if t.car == nil or not valid(t.car) then
			-- No car yet: to you, and look again there.
			if dist(tx, ty, px, py) <= ARRIVE_M then
				local car, what = tow_target(px, py, pz)
				if car == nil then
					log("tow: nothing to tow near you")
					u.doing = "nothing to tow"
					call("TASK::TASK_VEHICLE_DRIVE_WANDER", "h,h,f32,u32,b->", driver, truck, 14.0, WANDER_FLAGS, false)
					tow_finish(u, "driving off")
					return
				end
				t.car = car
				log("tow: taking " .. what)
			elseif u.polls % 6 == 0 then
				M.drive_to(u, px, py, pz)
			end
			return
		end
		local sx, sy, sz, sh = tow_place(t.car)
		if sx == nil or sy == nil or sz == nil or sh == nil then return end
		local d = dist(tx, ty, sx, sy)
		local _, speed = call("ENTITY::GET_ENTITY_SPEED", "h->f32", truck)
		local stopped = type(speed) == "number" and speed < 1.5
		if d <= 40 then t.close_at = t.close_at or C.time.now end
		if (d <= TOWK.snap_m and stopped) or d <= 3.0 or (t.close_at ~= nil and d <= 40 and C.time.now - t.close_at >= TOWK.park_s) then
			-- Into its place in front of the car, facing the car's way, stopped (at the
			-- truck's own height: it's on the same road).
			call("ENTITY::SET_ENTITY_COORDS_NO_OFFSET", "h,v3,b,b,b,f32->", truck, sx, sy, math.max(tz, sz) + 0.3, false, false, false, 0.0)
			call("ENTITY::SET_ENTITY_HEADING", "h,f32->", truck, sh)
			call("TASK::TASK_LEAVE_ANY_VEHICLE", "h,i32,i32->", driver, 0, 0)
			log(if d <= TOWK.snap_m then string.format("tow: in front of the car (it stopped %.0f m off its place)", d)
				else string.format("tow: put in front of the car (it could not drive closer than %.0f m)", d))
			t.stage, t.at = "out", C.time.now
			u.doing = "hooking up"
		elseif u.polls % 6 == 0 or dist(u.aim_x, u.aim_y, sx, sy) > 4 then
			if d > 40 then
				M.drive_to(u, sx, sy, sz)
			else
				call("TASK::TASK_VEHICLE_DRIVE_TO_COORD", "h,h,v3,f32,i32,u32,i32,f32,f32->", driver, truck, sx, sy, sz,
					6.0, 0, 0, WANDER_FLAGS, 1.0, 0.0)
				u.aim_x, u.aim_y = sx, sy
			end
		end
		return
	end
	local car = t.car
	if not valid(car) then
		log("tow: the car is gone")
		t.car = nil
		t.stage = "leave"
	end
	if t.stage == "out" or t.stage == "hook" then
		if in_car(ped, car) then
			if not t.told then
				t.told = true
				log("tow: waiting for you to get out of the car")
			end
			u.doing = "get out of the car"
			if C.time.now - t.at >= TOWK.out_s then
				log("tow: you stayed in the car")
				t.stage = "leave"
			end
			return
		end
		local cx, cy, cz = position(car)
		local dx, dy = position(driver :: string)
		if cx == nil or cy == nil or cz == nil or dx == nil or dy == nil then return end
		local _, ch = call("ENTITY::GET_ENTITY_HEADING", "h->f32", car)
		local fx, fy = cx, cy
		if type(ch) == "number" then fx, fy = cx - math.sin(ch) * 2.6, cy + math.cos(ch) * 2.6 end -- the car's front
		if t.stage == "out" then
			if dist(dx, dy, fx, fy) <= 2.2 or C.time.now - t.at >= 20 then
				t.stage, t.at = "hook", C.time.now
				log("tow: hooking it up")
			elseif u.polls % 4 == 0 then
				call("TASK::TASK_GO_TO_COORD_ANY_MEANS", "h,v3,f32,h,b,u32,f32->", driver, fx, fy, cz, 1.0, EMPTY_HANDLE, false, 0, -1.0)
			end
			return
		end
		F.kneel(driver :: string, cx, cy)
		if C.time.now - t.at < TOWK.hook_s then return end
		F.stand_up(driver)
		-- The game's tow truck hook, as its own scripts tow cars: the arm lowered,
		-- then 0x0E6ECF1C245613A7 (named ATTACH_VEHICLE_TO_CARGOBOB in the lists;
		-- (tow truck, car): it hooks the car on each of the truck's hooks). That one
		-- reads the truck's tow part without a check, so only on a truck the game
		-- says is a tow truck; else the hook's own attach (which checks).
		call("VEHICLE::SET_VEHICLE_DISABLE_TOWING", "h,b->", car, false)
		call("VEHICLE::SET_VEHICLE_TOW_TRUCK_ARM_POSITION", "h,f32->", truck, 0.0)
		local _, _, tz0 = position(truck :: string)
		if tz0 ~= nil then t.dz = math.clamp(cz - tz0, -1.0, 1.0) end -- both on the ground still
		local _, is_tow = call("VEHICLE::_VEHICLE_IS_TOW_TRUCK", "h->b", truck)
		t.is_tow = is_tow == true
		if is_tow == true then
			call("VEHICLE::ATTACH_VEHICLE_TO_CARGOBOB", "h,h,i32,v3->", truck, car, 0, 0.0, 0.0, 0.0)
			t.tries = 1
		else
			log("tow: the game doesn't call it a tow truck: the hook's own attach")
			call("VEHICLE::_ATTACH_ENTITY_TO_TOW_TRUCK", "h,h,b,i32,i32->", truck, car, true, 0, 0)
			t.tries = 2
		end
		t.stage, t.at = "check", C.time.now
		return
	end
	if t.stage == "check" then
		if C.time.now - t.at < 1.0 then return end
		if tow_attached(truck :: string, car) then
			call("VEHICLE::_ALLOW_TOW_TRUCK_ENTITY_DETACH", "h,b->", truck, false)
			log("tow: the car is on the hook")
			t.hooked = true
			t.stage = "leave"
		elseif t.tries == 1 then
			-- The other way in: the hook's own attach.
			call("VEHICLE::_ATTACH_ENTITY_TO_TOW_TRUCK", "h,h,b,i32,i32->", truck, car, true, 0, 0)
			t.tries, t.at = 2, C.time.now
		elseif OPT.tow_fixed then
			-- The hook won't take it: the car is carried fixed behind the truck instead
			-- (ATTACH_ENTITY_TO_ENTITY, as viDuty attaches its dog to a car).
			local ok = TOWK.fix(t, car, truck :: string)
			log("tow: the hook did not take: the car is fixed behind the truck instead" .. (if ok then "" else " (failed)"))
			t.fixed = ok
			t.stage = "leave"
		else
			log("tow: the hook did not take: the truck leaves without the car")
			t.stage = "leave"
		end
		return
	end
	if t.stage == "leave" then
		call("TASK::TASK_ENTER_VEHICLE", "h,h,i32,i32,f32,i32->", driver, truck, 20000, -1, 1.0, 0)
		t.stage, t.at = "board", C.time.now
		u.doing = if t.hooked or t.fixed then "towing it away" else "leaving"
		return
	end
	if t.stage == "board" then
		local ok, seated = call("PED::IS_PED_SITTING_IN_VEHICLE", "h,h->b", driver, truck)
		if (ok and seated == true) or C.time.now - t.at >= 25 then
			if t.hooked and OPT.tow_fixed and TOWK.fix_for_drive and car ~= nil and valid(car) then
				-- Off the hook, then (a poll later, once the game has let go) fixed behind.
				if t.unhook_at == nil then
					call("VEHICLE::DETACH_VEHICLE_FROM_TOW_TRUCK", "h,h->", truck, car)
					t.unhook_at = C.time.now
					return
				elseif C.time.now - t.unhook_at < 0.5 then
					return
				end
				t.hooked = false
				t.fixed = TOWK.fix(t, car, truck :: string)
				log(if t.fixed then "tow: off the hook, fixed behind the truck for the drive"
					else "tow: off the hook, but it would not go on behind: the truck leaves without it")
			end
			if t.hooked or t.fixed then
				local best, best_d = IMPOUND[1], math.huge
				for _, l in IMPOUND do
					local d = dist(l[1], l[2], tx, ty)
					if d < best_d then best, best_d = l, d end
				end
				t.lot = best
				call("TASK::TASK_VEHICLE_DRIVE_TO_COORD", "h,h,v3,f32,i32,u32,i32,f32,f32->", driver, truck,
					best[1], best[2], best[3], TOWK.tow_v, 0, 0, WANDER_FLAGS, 10.0, 0.0)
				log(string.format("tow: off to the impound lot %.0f m away", best_d))
				t.from = { tx, ty }
			else
				call("TASK::TASK_VEHICLE_DRIVE_WANDER", "h,h,f32,u32,b->", driver, truck, 14.0, WANDER_FLAGS, false)
			end
			t.stage, t.at = "away", C.time.now
		end
		return
	end
	if t.stage == "away" then
		if t.hooked and car ~= nil and valid(car) and not t.dropped and not tow_attached(truck :: string, car) then
			-- Off the hook on the way (live 2026-12-19, ~150 m out): it goes on fixed behind
			-- the truck instead, if it's still close; never left in the road by the truck.
			t.dropped = true
			local cx, cy = position(car)
			local _, speed = call("ENTITY::GET_ENTITY_SPEED", "h->f32", truck)
			local gap = if cx ~= nil and cy ~= nil then dist(cx, cy, tx, ty) else math.huge
			local from = t.from
			log(string.format("tow: the car came off the hook (%.0f m out, the truck at %.0f m/s, the car %.0f m from it)",
				if from ~= nil then dist(tx, ty, from[1], from[2]) else -1, if type(speed) == "number" then speed else -1, gap))
			if OPT.tow_fixed and gap <= 30 then
				local ok = TOWK.fix(t, car, truck :: string)
				if ok then
					t.hooked, t.fixed, t.dropped = false, true, false
					log("tow: the car is fixed behind the truck instead")
				end
			end
		end
		local lot = t.lot
		if lot ~= nil and dist(tx, ty, lot[1], lot[2]) <= 25 then
			call("TASK::TASK_VEHICLE_DRIVE_WANDER", "h,h,f32,u32,b->", driver, truck, 14.0, WANDER_FLAGS, false)
			tow_finish(u, "the car is at the impound lot")
		elseif dist(tx, ty, px, py) >= TOWK.gone_m then
			tow_finish(u, if t.hooked then "towed it away" elseif t.fixed then "towed it away (fixed behind)" else "driving off")
		elseif C.time.now - t.at >= 600 then
			tow_finish(u, "time is up")
		end
	end
end

-- The Tow Truck contact was pressed.
local function call_tow(): boolean
	local cur = C.active_unit("tow")
	if cur ~= nil and cur.phase ~= "gone" then
		log("tow: one is already on its way")
		return false
	end
	local ped = me()
	if ped == nil then return false end
	local px, py, pz = position(ped)
	if px == nil or py == nil or pz == nil then return false end
	local car, what = tow_target(px, py, pz)
	local mission = false
	if car ~= nil then
		local _, m = call("ENTITY::IS_ENTITY_A_MISSION_ENTITY", "h->b", car)
		mission = m == true
	end
	log("tow truck called: " .. (if car ~= nil then "for " .. what .. (if mission then " (the game keeps it: a mission car)" else "")
		else "no car near you yet"))
	local ok, _why, _wait, u = M.send(TOW_SVC)
	if ok and u ~= nil then u.tow = { stage = "drive", car = car, at = C.time.now } end
	return true
end

T.TOWK = TOWK
T.call_tow = call_tow
T.tow_poll = tow_poll
T.tow_finish = tow_finish
T.watch_your_car = watch_your_car
return T
