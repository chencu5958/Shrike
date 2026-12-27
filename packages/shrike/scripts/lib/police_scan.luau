local S = {}
-- Threat scanning: the shared sweep every unit of a scene reads, the waypoint
-- sweep and the gang/security group table. Split out of police.luau (DESIGN.md,
-- section 9); the engagement itself stays in police.luau.
local C = require("@/core")
local Dir = require("@/director")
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
local weapon_heat_of = C.weapon_heat_of
local OPT = C.OPT
local units = C.units
local THREAT_M = C.THREAT_M
local THREAT_COOL_S = C.THREAT_COOL_S
local inside_point = Ctx.inside_point
local nearby_interiors = Ctx.nearby_interiors
local is_lead = Ctx.is_lead
local push_lead = Ctx.push_lead
local leads_of = Ctx.leads_of
C.need("police_scan", Ctx, "inside_point", "is_lead", "leads_of", "nearby_interiors", "push_lead")
C.need("police_scan", Dir, "mark_cap")

-- Every ped any scene has marked hot, so a crew of another scene that is
-- fighting within reach of this one joins in: the per-incident list alone
-- meant a unit called for something else never saw a fight next door.
local HOT: { [string]: number } = {}

local function scan_shared_threats(u: Unit, ped: string, px: number, py: number, pz: number)
	local inc = u.incident
	if inc == nil then return end
	local shared_hot, shared_suspects = inc.hot, inc.suspects
	local now = C.time.now
	if now - inc.last_scan < 1.1 then return end
	inc.last_scan = now
	for p, at in shared_hot do
		if not alive(p) or now - at > THREAT_COOL_S then shared_hot[p] = nil end
	end
	for p, at in shared_suspects do
		if not alive(p) or now - at > 8.0 then shared_suspects[p] = nil end
	end
	for p, at in HOT do
		if not alive(p) or now - at > THREAT_COOL_S then HOT[p] = nil end
	end
	for i = #inc.leads, 1, -1 do
		if now - inc.leads[i].at > 120.0 then table.remove(inc.leads, i) end
	end
	local cops: { string } = {}
	for _, v in C.units_in(inc, "police") do
		if v.phase == "out" then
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
							if on_them == true then
								hot = true
								-- Someone is shooting at one of this scene's officers:
								-- the scene records it so every crew opens up its range
								-- and answers the shooter (see police.luau, reach).
								inc.under_fire = now
								break
							end
						end
					end
					if hot then
						shared_hot[p] = now
						HOT[p] = now
					end
				end
			end
		end
	end
	-- Waypoint assault alerts of this scene (kept fresh by the assault unit):
	-- the waypoint is a disturbance in progress, so anyone around it who is
	-- not police goes into this scene's hot list at once, for its units.
	local alerts = inc.alerts
	if alerts ~= nil then
		for i = #alerts, 1, -1 do
			if now - alerts[i].at > 30.0 then table.remove(alerts, i) end
		end
		local marked, seen_n = 0, 0
		local alert_seen: { [string]: boolean } = {}
		local alert_cand: { { p: string, d: number } } = {}
		local function alert_people(ax2: number, ay2: number, az2: number)
			for _, p in people_near(ax2, ay2, az2, 35.0, ped) do
				-- A man on the ground (dead or dying) is not re-marked on every
				-- sweep: doing so put him straight back into the threat list the
				-- unit had just cleared, and the crew never stopped shooting long
				-- enough to search the building.
				if alive(p) and not C.downed(p) and alert_seen[p] == nil then
					local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
					if cop ~= true then
						alert_seen[p] = true
						local x, y = position(p)
						local d = if x ~= nil and y ~= nil then dist(x, y, ax2, ay2) else 99.0
						table.insert(alert_cand, { p = p, d = d })
					end
				end
			end
		end
		for _, a in alerts do
			alert_people(a.x, a.y, a.z)
			local agz = C.ground_z(a.x, a.y)
			if agz ~= nil and math.abs(agz - a.z) > 2.0 then alert_people(a.x, a.y, agz) end
		end
		seen_n = #alert_cand
		table.sort(alert_cand, function(a: any, b: any): boolean return a.d < b.d end)
		-- Only the closest few at the waypoint are marked at a time: a busy
		-- street can have 90 people in the circle, and putting all of them into
		-- every unit's threat list at once blows the Luau tick budget. The
		-- director raises that cap as the scene's pressure grows (a big armed
		-- group needs more than six targets marked at once).
		local mark_cap = Dir.mark_cap(inc.director)
		for i = 1, math.min(#alert_cand, mark_cap) do
			shared_hot[alert_cand[i].p] = now
			HOT[alert_cand[i].p] = now
			marked += 1
		end
		if marked > 0 and now - inc.alert_log_at >= 10.0 then
			inc.alert_log_at = now
			log(string.format("police unit: assault alert at the waypoint: %d closest of %d near it treated as hostile", marked, seen_n))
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
					local heat = weapon_heat_of(w)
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


-- Waypoint distraction: the officers were told there are armed criminals at
-- the map waypoint, so they scan a wider 45 m circle around the site and treat
-- anyone who is armed (even a holstered pistol), in a gang/security group, or
-- already fighting/shooting as a hostile target immediately - no hands-up
-- warning. Adding them to sc.threats sends the normal combat loop at them with
-- TASK_COMBAT_PED, which pulls the whole scene into a firefight and feeds heat.
local DISTRACTION_M = C.DISTRACTION_M -- one copy of the number: core.TUNING
-- One radius for both ends of a waypoint threat: the sweep keeps a target up to
-- this far from the marker, and the per-poll clean-up keeps it for the same
-- distance. Two different radii made targets in between appear and disappear
-- every second ("a threat lost" then "engaging" again).
local DISTRACTION_FAR_M = C.DISTRACTION_FAR_M
local faction_groups: { [number]: boolean }? = nil
local function faction_group(hash: number): boolean
	if faction_groups == nil then
		faction_groups = {}
		local joaat = (vise :: any).joaat
		if type(joaat) == "function" then
			local names = {
				"AMBIENT_GANG_BALLAS", "AMBIENT_GANG_FAMILY", "AMBIENT_GANG_MARABUNTE", "AMBIENT_GANG_SALVA",
				"AMBIENT_GANG_LOST", "AMBIENT_GANG_MEXICAN", "AMBIENT_GANG_WEICHENG", "AMBIENT_GANG_HILLBILLY",
				"SECURITY_GUARD", "SECUROBOB",
				"GANG_1", "GANG_2", "GANG_9", "GANG_10", "GANG_11", "GANG_12", "GANG_13", "GANG_14",
				"GANG_15", "GANG_16", "GANG_17", "GANG_18", "GANG_19", "GANG_20", "GANG_21", "GANG_22",
				"GANG_23", "GANG_24", "GANG_25", "GANG_26", "GANG_27", "GANG_28", "GANG_29", "GANG_30",
				"GANG_31", "GANG_32", "GANG_33", "GANG_34", "GANG_35", "GANG_36", "GANG_37", "GANG_38",
				"GANG_39", "GANG_40",
			}
			for _, n in names do
				local ok, h = pcall(joaat, n)
				if ok and type(h) == "number" then faction_groups[h] = true end
			end
		end
	end
	return faction_groups[hash] == true
end

local function distraction_scan(u: Unit, sc: any, ped: string, px: number, py: number, pz: number)
	local now = C.time.now
	local officers: { string } = {}
	for _, v in C.units_in(u.incident, "police") do
		if v.phase == "out" then
			for _, o in v.crew do
				if alive(o) then officers[#officers + 1] = o :: string end
			end
		end
	end
	-- Everyone in range of the waypoint or of any officer on it: officers that
	-- walked into a building see the people inside (at their own interior spot),
	-- and a gang a little off the marker is still caught by the crew next to it.
	-- Assault mode (option) sweeps a wider circle around the waypoint, at the
	-- terrain height too, and into the interior spots of the buildings there.
	local assault = OPT.assault ~= false
	local reach = if assault then DISTRACTION_M + 15.0 else DISTRACTION_M
	local near_set: { [string]: boolean } = {}
	local near_n = 0
	local function add_near(x: number, y: number, z: number, r: number)
		if near_n >= 24 then return end -- keep each scan to a few dozen non-police people
		-- people_near returns an array: a one-variable loop would give the
		-- indices (1..n), not the ped handles.
		for _, p in people_near(x, y, z, r, ped) do
			if near_n >= 24 then break end
			if near_set[p] == nil then
				-- Filter police here: the list order from the game is arbitrary
				-- (hash order), so capping before filtering filled the 24 slots
				-- with nothing but ambient cops at a police-heavy spot and the
				-- scan reported 0 people with a crowd standing around.
				local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
				if cop ~= true then
					near_set[p] = true
					near_n += 1
				end
			end
		end
	end
	add_near(px, py, pz, reach)
	local gz = C.ground_z(px, py)
	if gz ~= nil and math.abs(gz - pz) > 2.0 then add_near(px, py, gz, reach) end
	-- Officer circles only where the anchor circle does not already cover the
	-- ground: with twenty officers around a waypoint this used to mean twenty
	-- more people_near sweeps per scan, which blew the Luau tick budget once
	-- the director started sending large responses. Extra circles are spaced at
	-- least one officer reach apart and capped at five.
	local officer_reach = if assault then 35.0 else 25.0
	local centers: { { number } } = { { px, py, reach } }
	for _, o in officers do
		if #centers > 5 then break end
		local ox, oy, oz = position(o)
		if ox ~= nil and oy ~= nil then
			local covered = dist(ox, oy, px, py) <= math.max(0.0, reach - officer_reach)
			if not covered then
				for _, c in centers do
					if dist(ox, oy, c[1], c[2]) < officer_reach then covered = true; break end
				end
			end
			if not covered then
				table.insert(centers, { ox, oy, officer_reach })
				add_near(ox, oy, oz or pz, officer_reach)
			end
		end
	end
	if assault then
		for i, sp in nearby_interiors(px, py, pz) do
			if i > 3 then break end
			add_near(sp.x, sp.y, sp.z, 15.0)
		end
	end
	if sc.dt_dbg == nil then
		sc.dt_dbg = true
		local ainfo = "no alert"
		local alerts = if u.incident ~= nil then u.incident.alerts else nil
		if alerts ~= nil and #alerts > 0 then
			local a = alerts[1]
			ainfo = string.format("alert (%.1f, %.1f, %.1f)x%d", a.x, a.y, a.z, #alerts)
		end
		log(string.format("police unit: scan debug: anchor (%.1f, %.1f, %.1f) r=%.0f non-cop=%d circles=%d; %s",
			px, py, pz, reach, near_n, #centers, ainfo))
	end
	local seen, fresh, targets = 0, 0, 0
	local found: { { p: string, heat: number } } = {}
	local why_new: { string } = {}
	for p, _v in near_set do
		if alive(p) then
			local _, cop = call("PED::_IS_PED_A_COP", "h->b", p)
			if cop ~= true then
				seen += 1
				local is_new = sc.threats[p] == nil
				local hit = not is_new
				local how: string? = nil
				if is_new then
					if OPT.assault ~= false then
						-- Assault mode: attack the area itself. Anyone at the
						-- waypoint who is not police is a target, like bodyguards
						-- told to clear the place; no need to ask the game about
						-- each one (keeps a 90-person crowd within the tick budget).
						hit, how = true, "in the area"
					else
						local armed, grp, rel_you, rel_cop = nil, nil, nil, nil
						local _, a = call("WEAPON::IS_PED_ARMED", "h,i32->b", p, 7)
						armed = a
						local _, g = call("PED::GET_PED_RELATIONSHIP_GROUP_HASH", "h->u32", p)
						grp = g
						local _, ry = call("PED::GET_RELATIONSHIP_BETWEEN_PEDS", "h,h->u32", p, ped)
						rel_you = ry
						for _, o in officers do
							local _, r = call("PED::GET_RELATIONSHIP_BETWEEN_PEDS", "h,h->u32", p, o)
							if type(r) == "number" and (rel_cop == nil or r > rel_cop) then rel_cop = r end
						end
						if armed == true then how = "armed"
						elseif type(grp) == "number" and faction_group(grp) then how = "faction"
						-- Hostile toward the player or toward the police (4 = dislike,
						-- 5 = hate): gang members who happen to be unarmed are still
						-- targets, and our officers are in the COP group so any gang
						-- that hates the police shows up here whatever its group name.
						elseif type(rel_you) == "number" and rel_you >= 4 then how = "hostile to you"
						elseif type(rel_cop) == "number" and rel_cop >= 4 then how = "hostile to police"
						end
						if how == nil then
							local _, sel = call("WEAPON::GET_SELECTED_PED_WEAPON", "h->u32", p)
							if type(sel) == "number" and sel ~= 0 and sel ~= 0xA2719263 then how = "weapon in hand" end
						end
						if how == nil then
							local _, shooting = call("PED::IS_PED_SHOOTING", "h->b", p)
							local _, melee = call("PED::IS_PED_IN_MELEE_COMBAT", "h->b", p)
							if shooting == true then how = "shooting"
							elseif melee == true then how = "fighting"
							end
						end
						if how == nil then
							-- Weapon up and aiming = provoking, even before a shot.
							local _, aiming = call("PED::_IS_PED_AIMING", "h->b", p)
							if aiming == true then how = "aiming at you" end
						end
						if how == nil then
							for _, o in officers do
								local _, c = call("PED::IS_PED_IN_COMBAT", "h,h->b", p, o)
								if c == true then how = "in combat with police"; break end
							end
						end
						if how ~= nil then hit = true end
						if not hit and is_lead(u) then
							-- What the game says about people at the waypoint who were
							-- not taken as targets (first few a dispatch), so a missed
							-- gang shows its group hash and relations in the log.
							sc.dt_seen = sc.dt_seen or {}
							sc.dt_n = sc.dt_n or 0
							if sc.dt_seen[p] == nil and sc.dt_n < 8 then
								sc.dt_seen[p] = true
								sc.dt_n += 1
								log(string.format("police unit: waypoint ped skipped: group 0x%X armed=%s relYou=%s relCop=%s",
									if type(grp) == "number" then grp else 0, tostring(armed), tostring(rel_you), tostring(rel_cop)))
							end
						end
					end
				end
				if hit then
					-- A person found through an interior spot can sit in interior
					-- space hundreds of metres away in world coordinates: the
					-- debug showed an officer walking at a target 170 m off that
					-- was "inside" a building. Nobody can drive or walk to that,
					-- so it never enters the list.
					local tx2, ty2 = position(p)
					if tx2 == nil or ty2 == nil or dist(tx2, ty2, px, py) <= DISTRACTION_FAR_M then
						targets += 1
						sc.threats[p] = now
						local _, w = call("WEAPON::GET_SELECTED_PED_WEAPON", "h->u32", p)
						local heat = weapon_heat_of(w)
						sc.threat_heat[p] = heat
						found[#found + 1] = { p = p, heat = heat }
						if is_new then
							fresh += 1
							if how ~= nil then table.insert(why_new, how) end
						end
					end
				end
			end
		end
	end
	if is_lead(u) then
		if fresh > 0 and now - (sc.dt_log_at or -99.0) >= 2.0 then
			sc.dt_log_at = now
			log(string.format("police unit: %d armed/gang target(s) at the waypoint (%s), no warning - engaging",
				fresh, if #why_new > 0 then table.concat(why_new, ", ") else "threat"))
		end
		-- A summary line every 10 s (and once at the start) so a waypoint with
		-- nobody to fight, or a missed gang, is clear from the log.
		if sc.dt_sum_at == nil or now - sc.dt_sum_at >= 10.0 then
			sc.dt_sum_at = now
			log(string.format("police unit: waypoint scan: %d person(s) in range, %d target(s)", seen, targets))
		end
	end
	-- Share the result with the other units of the scene so they do not each
	-- repeat the sweep.
	if u.incident ~= nil then
		u.incident.dscan = found
		u.incident.dscan_at = now
	end
end

S.HOT = HOT
S.scan_shared_threats = scan_shared_threats
S.distraction_scan = distraction_scan
S.DISTRACTION_FAR_M = DISTRACTION_FAR_M
return S
