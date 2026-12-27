local U = {}
-- Shrike phone UI: the 911 call state, input, 911/Tow contacts and the call screen drawn to the phone display.
local C = require("@/core")
local About = require("@/about")
local D = require("@/data")
local Dir = require("@/director")
local M = require("@/dispatch")
local T = require("@/tow")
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
local TOWK = T.TOWK

----------------------------------------------------------------------------
-- The call
----------------------------------------------------------------------------

local contact_id: number? = nil
local next_try = 0.0
local call_state = "idle" -- idle | ringing | menu | sent | ended
local state_at = 0.0
local selected = 1
local sent_svc: Service? = nil
local sent_unit: any = nil -- the unit this call screen just sent
local answered_at = 0.0
local said_answer = false
local was_answered = false
local game_time = ""

local MENU = { "police", "fire", "ems", "hangup" }

-- The self-drawn Shrike panel: live response status + live settings toggles.
local settings_open = false
local settings_sel = 1
local settings_page = 1 -- settings rows are paged (6 a page); buttons stay pinned below
local panel_page = 1 -- 1 = status, 2 = settings, 3 = beta
local unit_page = 1
local beta_sel = 1
local scene_sel = 1 -- which scene the status page shows (player's first)
local sprite_warn_at: number? = nil -- last time the high sprite-count warning was logged
local dispatch_prompt = false -- target picker open (only shown when a waypoint is set)
local dispatch_sel = 1 -- 1 = you, 2 = map waypoint
local dispatch_note: string? = nil -- result of the last dispatch press on STATUS
local dispatch_note_ok: boolean? = nil -- true sent, false refused, nil neutral
local SETTINGS_ROWS = {
	{ key = "kneel", label = "Medic kneel", detail = "Medics kneel by patients" },
	{ key = "hose", label = "Fire hose", detail = "Firefighters hose fires on foot" },
	{ key = "cannon", label = "Water cannon", detail = "Driver aims the water cannon" },
	{ key = "tow", label = "Tow contact", detail = "Show Tow Truck contact" },
	{ key = "tow_fixed", label = "Fixed tow", detail = "Carry the car if hook fails" },
	{ key = "bystander", label = "Bystander 911", detail = "Passers-by can call 911 near you" },
	{ key = "auto_ems", label = "Auto EMS", detail = "Ambulance if officers hurt" },
	{ key = "auto_fire", label = "Auto fire", detail = "Fire dept for nearby fires" },
	{ key = "wanted_punish", label = "Wanted stars", detail = "Stars when you attack officers" },
	{ key = "assault", label = "Waypoint assault", detail = "Waypoint police go in guns out" },
	{ key = "exempt", label = "Crash exempt", detail = "Your crashes are not reported" },
	{ key = "k9", label = "K9 unit", detail = "Police dog with SWAT/NOOSE" },
}
local SETTINGS_RESET = #SETTINGS_ROWS + 1
local SETTINGS_ABOUT = SETTINGS_RESET + 1
-- BETA page: experimental / unstable features only, kept apart from the
-- ordinary settings so they are easy to switch off when they misbehave.
local BETA_ROWS = {
	{ key = "coast_guard", label = "Coast Guard", detail = "Boats for water calls and water waypoints" },
	{ key = "tank", label = "Tank", detail = "Allow tank as last resort" },
	{ key = "john_wick", label = "John Wick mode", detail = "Infantry & SWAT waves only (no air, no tank)" },
}
-- Long "doing" strings shortened for the unit list (each letter is one sprite,
-- and the kit drops anything past 360 a frame).
local SHORT_DOING: { [string]: string } = {
	["to waypoint"] = "to WP",
	["heading to waypoint"] = "to WP",
	["walking to the waypoint"] = "walking to WP",
	["waiting for the scene to be safe"] = "holding back",
	["warning an armed suspect"] = "warning suspect",
	["searching from the air"] = "searching (air)",
	["helping at another scene"] = "to help",
}

-- The call screen sits in VISE's calibrated phone screen rectangle
-- (vise.gameui.phone.screen_rect), a stable screen-space box: no 3D phone
-- projection, so it stays put on the glass and does not shimmer.

local function set_state(s: string)
	call_state, state_at = s, C.time.now
end

local function service(key: string): Service?
	for _, s in SERVICES do
		if s.key == key then return s end
	end
	return nil
end

-- The game actions behind the phone's own navigation (game menu, script pad,
-- frontend families; VISE's ui_kit_game.luau): off while the call screen is up,
-- so the Contacts list under it stays still.
local BLOCK = {
	0x911CB09E, 0x0DC15ADD, 0x6319DB71, -- up
	0x4403F97F, 0xB1DA5574, 0x05CA7C52, -- down
	0xAD7FCC5B, 0x1AF81D9E, 0xA65EBAB4, -- left
	0x65F9EC5B, 0x82A9B758, 0xDEB34313, -- right
	0x43DBF61F, 0x37933367, 0xC7B5340A, -- accept
	0x308588E6, 0x22A3B800, 0x156F7119, -- back
}

-- One press registers once: just_pressed is already true only on the tick of
-- the press, but a pad key that also arrives as its keyboard/game key (or a
-- frame that runs the tick twice) must not count as a second press. The
-- debounce is per action: a global cooldown dropped the confirm/next press
-- when a direction was tapped right before it.
local last_press_at: { [string]: number } = {}
local function pressed(key: string, pad: string, game_key: string?): boolean
	local now = C.time.now
	local last = last_press_at[key]
	if last ~= nil and now - last < 0.12 then return false end
	local hit = vise.input.just_pressed(key) or vise.input.pad_just_pressed(pad :: any)
		or (game_key ~= nil and vise.input.just_pressed(game_key))
	if hit then last_press_at[key] = now end
	return hit
end

-- Enter or A (cross on a PlayStation pad) selects; R or B goes back.
local function select_pressed(): boolean return pressed("ENTER", "A") end
local function back_pressed(): boolean return pressed("BACKSPACE", "B", "R") end

local function phone_open(): boolean
	local p = vise.gameui and vise.gameui.phone
	return type(p) == "table" and type(p.is_open) == "function" and p.is_open() == true
end

local function hang_up(why: string)
	if call_state == "idle" or call_state == "ended" then return end
	play("hangup")
	log("call ended: " .. why)
	set_state("ended")
end

local function choose(key: string)
	if key == "hangup" then
		play("bye")
		set_state("ended")
		log("call ended: you hung up")
		return
	end
	local svc = service(key)
	if svc == nil then return end
	local ok, _why, _wait, u = M.send(svc)
	if ok then
		play(svc.line)
		sent_unit = u
	else
		play("busy")
		sent_unit = nil
	end
	sent_svc = svc
	set_state("sent")
end

local COMPASS = { "N", "NE", "E", "SE", "S", "SW", "W", "NW" }
local function compass_of(dx: number, dy: number): string
	local i = (math.floor((math.atan2(dx, dy) * 180 / math.pi + 22.5) / 45) % 8) + 1
	return COMPASS[i]
end

-- The map waypoint as a short label for the panel: distance and compass
-- direction from the player ("240 m NE"), plus whether a car can get near it
-- (when no road is within reach the officers go in on foot), or nil when
-- there is no waypoint.
local function waypoint_info(): { label: string, reachable: boolean }?
	local wx, wy, wz = M.waypoint()
	if wx == nil or wy == nil or wz == nil then return nil end
	local ped = me()
	if ped == nil then return nil end
	local px, py = position(ped)
	if px == nil or py == nil then return nil end
	local reachable = M.waypoint_reachable(wx, wy, wz)
	return { label = string.format("%d m %s", math.floor(dist(px, py, wx, wy) + 0.5), compass_of(wx - px, wy - py)), reachable = reachable }
end

-- The active scene at the map waypoint, if police were already sent there.
local function waypoint_scene(): any?
	local wx, wy, wz = M.waypoint()
	if wx == nil or wy == nil or wz == nil then return nil end
	return C.find_incident({ x = wx, y = wy, z = wz })
end

-- STATUS page rows: one header per scene (a call to the player, or a fixed
-- waypoint site) with that scene's own heat and threat count, then the units
-- of that scene. Scenes in different areas stay separate instead of being
-- summed into one number; a scene's units are never mixed under another.
-- The panel shows one scene at a time (switched with LEFT/RIGHT, paged with
-- UP/DOWN): the player's own scene first, then waypoint scenes by distance.
type ScenePage = { inc: any, label: string, heat: number, threats: number, shooters: number, lines: { string } }
local function status_rows(): ({ ScenePage }, number)
	local now = C.time.now
	local ped = me()
	local px, py = nil, nil
	if ped ~= nil then px, py = position(ped) end
	local scenes: { ScenePage } = {}
	for _, inc in C.incidents do
		local us: { any } = {}
		local heat, threats = 0.0, 0
		for _, u in units do
			if u.incident == inc and u.phase ~= "gone" and u.phase ~= "leave" then
				table.insert(us, u)
				if u.svc.key == "police" and u.lead == true and u.scene ~= nil then
					heat = math.max(heat, u.scene.heat or 0.0)
					for p, at in u.scene.threats do
						if alive(p) and now - at <= 20.0 then threats += 1 end
					end
				end
			end
		end
		if #us > 0 then
			local label = "YOU"
			if inc.site ~= nil then
				if px ~= nil and py ~= nil then
					label = string.format("WP %d m %s", math.floor(dist(px, py, inc.site.x, inc.site.y) + 0.5),
						compass_of(inc.site.x - px, inc.site.y - py))
				else
					label = "WAYPOINT"
				end
			end
			table.sort(us, function(a: any, b: any): boolean
				if (a.lead == true) ~= (b.lead == true) then return a.lead == true end
				return (a.sent_at or 0) < (b.sent_at or 0)
			end)
			local lines: { string } = {}
			for _, u in us do
				local who = u.who or u.role or u.svc.key
				who = string.gsub(who, "^Vice City ", "")
				who = string.gsub(who, "^the ", "")
				who = string.gsub(who, "%s+%b()$", "")
				local doing = u.doing or ""
				doing = SHORT_DOING[doing] or doing
				local s = string.format("%s - %s", who, doing)
				if #s > 28 then s = string.sub(s, 1, 26) .. ".." end
				table.insert(lines, s)
			end
			table.insert(scenes, { inc = inc, label = label, heat = heat, threats = threats, shooters = threats, lines = lines })
		end
	end
	table.sort(scenes, function(a: ScenePage, b: ScenePage): boolean
		if (a.inc.site == nil) ~= (b.inc.site == nil) then return a.inc.site == nil end
		if a.inc.site ~= nil and b.inc.site ~= nil and px ~= nil and py ~= nil then
			return dist(px, py, a.inc.site.x, a.inc.site.y) < dist(px, py, b.inc.site.x, b.inc.site.y)
		end
		return a.inc.id < b.inc.id
	end)
	local units_n = 0
	for _, sc in scenes do units_n += #sc.lines end
	return scenes, units_n
end

-- Sound and panel note for a refused dispatch press.
local function dispatch_refused(why: string?, wait: number?, to_waypoint: boolean)
	play("busy")
	dispatch_note_ok = false
	if why == "no_waypoint" then
		dispatch_note = "Not sent: no map waypoint set."
	elseif why == "busy" and type(wait) == "number" then
		dispatch_note = string.format("Not sent: police already on the way%s (%d s).",
			if to_waypoint then " to the waypoint" else "", math.ceil(wait))
	else
		dispatch_note = "Not sent: police are unavailable."
	end
end

-- Send police to the player (the default target).
local function dispatch_to_player()
	local ok, why, wait = M.call_police()
	if ok then
		play("police")
		dispatch_note, dispatch_note_ok = "Police are on the way to you.", true
	else
		dispatch_refused(why, wait, false)
	end
end

-- Send police to the map waypoint, only after the player picked it.
local function dispatch_to_waypoint()
	local wp = waypoint_info()
	local ok, why, wait = M.send_distraction()
	if ok then
		play("police")
		dispatch_note = string.format("Police are on the way to the waypoint (%s)%s.",
			if wp ~= nil then wp.label else "map waypoint",
			if wp ~= nil and not wp.reachable then " on foot" else "")
		dispatch_note_ok = true
	else
		dispatch_refused(why, wait, true)
	end
end

local function call_tick()
	if call_state == "idle" then
		if settings_open then
			for _, h in BLOCK do
				call("PAD::DISABLE_CONTROL_ACTION", "i32,u32,b->", 0, h, false)
			end
			if dispatch_prompt then
				if pressed("UP", "DPAD_UP") then
					dispatch_sel = 1
				elseif pressed("DOWN", "DPAD_DOWN") then
					dispatch_sel = 2
				elseif select_pressed() then
					dispatch_prompt = false
					if dispatch_sel == 2 then dispatch_to_waypoint() else dispatch_to_player() end
				elseif back_pressed() then
					dispatch_prompt = false
					dispatch_note, dispatch_note_ok = "Dispatch cancelled.", nil
				end
				return
			end
			if panel_page == 1 then
				-- STATUS: LEFT/RIGHT switches scenes (past the last scene:
				-- SETTINGS), UP/DOWN pages this scene's units.
				local scenes = status_rows()
				local n = #scenes
				scene_sel = math.clamp(scene_sel, 1, math.max(1, n))
				if pressed("LEFT", "DPAD_LEFT") then
					if scene_sel > 1 then
						scene_sel -= 1
						unit_page = 1
					else
						panel_page = 2
					end
				elseif pressed("RIGHT", "DPAD_RIGHT") then
					if scene_sel < n then
						scene_sel += 1
						unit_page = 1
					else
						panel_page = 2
					end
				elseif pressed("UP", "DPAD_UP") then
					if unit_page > 1 then unit_page -= 1 end
				elseif pressed("DOWN", "DPAD_DOWN") then
					local lines = if n > 0 then scenes[scene_sel].lines else {}
					local pages = math.max(1, math.ceil(#lines / 4))
					if unit_page < pages then unit_page += 1 end
				elseif select_pressed() then
					-- Police to the player by default; a map waypoint is only
					-- a target when picked in the prompt, never a silent redirect.
					dispatch_note = nil
					if waypoint_info() ~= nil then
						dispatch_prompt = true
						dispatch_sel = 1
					else
						dispatch_to_player()
					end
				end
			elseif panel_page == 2 then
				if pressed("LEFT", "DPAD_LEFT") then
					panel_page = 1
				elseif pressed("RIGHT", "DPAD_RIGHT") then
					panel_page = 3
				elseif pressed("UP", "DPAD_UP") then
					settings_sel = if settings_sel <= 1 then SETTINGS_ABOUT else settings_sel - 1
				elseif pressed("DOWN", "DPAD_DOWN") then
					settings_sel = if settings_sel >= SETTINGS_ABOUT then 1 else settings_sel + 1
				elseif select_pressed() then
					if settings_sel == SETTINGS_RESET then
						C.reset_settings()
						log("settings reset to defaults")
					elseif settings_sel == SETTINGS_ABOUT then
						panel_page = 4
					else
						local row = SETTINGS_ROWS[settings_sel]
						if row ~= nil then
							(OPT :: any)[row.key] = not (OPT :: any)[row.key]
							C.save_setting(row.key, (OPT :: any)[row.key])
							log(string.format("setting %s = %s (saved)", row.key, tostring((OPT :: any)[row.key])))
						end
					end
				end
			elseif panel_page == 3 then
				-- BETA page: unstable features only.
				if pressed("LEFT", "DPAD_LEFT") then
					panel_page = 2
				elseif pressed("RIGHT", "DPAD_RIGHT") then
					panel_page = 1
				elseif pressed("UP", "DPAD_UP") then
					beta_sel = if beta_sel <= 1 then #BETA_ROWS else beta_sel - 1
				elseif pressed("DOWN", "DPAD_DOWN") then
					beta_sel = if beta_sel >= #BETA_ROWS then 1 else beta_sel + 1
				elseif select_pressed() then
					local row = BETA_ROWS[beta_sel]
					if row ~= nil then
						(OPT :: any)[row.key] = not (OPT :: any)[row.key]
						C.save_setting(row.key, (OPT :: any)[row.key])
						log(string.format("setting %s = %s (saved)", row.key, tostring((OPT :: any)[row.key])))
					end
				end
			else
				-- ABOUT page (opened from SETTINGS): BACK or LEFT/RIGHT returns
				-- to SETTINGS instead of closing the panel.
				if back_pressed() or pressed("LEFT", "DPAD_LEFT") or pressed("RIGHT", "DPAD_RIGHT") then
					panel_page = 2
				end
			end
			if back_pressed() then
				settings_open = false
				dispatch_prompt = false
				dispatch_note = nil
			end
		end
		return
	end
	if call_state ~= "ended" and not phone_open() then
		hang_up("the phone was put away")
	end
	if call_state ~= "ended" then
		for _, h in BLOCK do
			call("PAD::DISABLE_CONTROL_ACTION", "i32,u32,b->", 0, h, false)
		end
	end
	local t = C.time.now - state_at
	if call_state == "ringing" then
		if t >= 2.9 and not said_answer then
			said_answer = true
			play("pickup")
		end
		if t >= 3.05 then
			play("answer")
			answered_at = C.time.now
			was_answered = true
			selected = 1
			set_state("menu")
		elseif back_pressed() then
			hang_up("cancelled while ringing")
		end
	elseif call_state == "menu" then
		if t < 0.3 then return end
		if pressed("UP", "DPAD_UP") then
			selected = if selected <= 1 then #MENU else selected - 1
		elseif pressed("DOWN", "DPAD_DOWN") then
			selected = if selected >= #MENU then 1 else selected + 1
		elseif select_pressed() then
			choose(MENU[selected])
		elseif back_pressed() then
			hang_up("you hung up")
		end
	elseif call_state == "sent" then
		if t >= 6.5 or back_pressed() then
			hang_up("done")
		end
	elseif call_state == "ended" then
		if t >= 1.2 then
			set_state("idle")
		end
	end
end

local function start_call()
	if call_state ~= "idle" then return end
	settings_open = false
	said_answer = false
	was_answered = false
	sent_svc = nil
	play("ring")
	set_state("ringing")
	log("calling 911")
end

local function contact_tick()
	local g = vise.gameui
	if type(g) ~= "table" or type(g.phone_contact_add) ~= "function" then
		if not warned["contact"] then
			warned["contact"] = true
			log("this VISE has no phone contacts (vise.gameui.phone_contact_add): update VISE")
		end
		return
	end
	if contact_id == nil then
		if C.time.now < next_try then return end
		next_try = C.time.now + 5
		local id, err = g.phone_contact_add("911", "Emergency services")
		if type(id) == "number" and id ~= 0 then
			contact_id = id
			log(string.format("911 contact added (id 0x%08X), version %s", id, VERSION))
		elseif not warned["add"] then
			warned["add"] = true
			log("911 contact not added yet: " .. tostring(err))
		end
		return
	end
	local hit = g.phone_contact_poll(contact_id :: number)
	if type(hit) == "number" and hit ~= 0 then
		start_call()
	end
end

----------------------------------------------------------------------------
-- The 911 app: our own drawn call screen (Police, Fire, Ambulance, hang up)
----------------------------------------------------------------------------

-- The stock Settings-screen trick (text_override / select_watch / label_rows)
-- was dropped: the hidden plug-in row only shows on some saves. The 911 tile
-- and the 911 contact both open the drawn call screen (draw_call below).

local tile_id: number? = nil
local tile_next_try = 0.0
local settings_tile_id: number? = nil
local settings_tile_next_try = 0.0

local function app_tick()
	local g = vise.gameui :: any
	if type(g) ~= "table" or type(g.phone) ~= "table" then return end
	local p = g.phone
	if type(p.app_add) ~= "function" or type(p.app_poll) ~= "function" then return end
	if tile_id == nil then
		if C.time.now < tile_next_try then return end
		tile_next_try = C.time.now + 5
		local icon: any = nil
		if type(g.picture_load) == "function" then
			local key = g.picture_load("@/assets/icon-shrike.png", "shrike_icon")
			if type(key) == "string" or type(key) == "number" then icon = key end
		end
		local id, err = p.app_add("shrike", "911", icon)
		if type(id) == "number" and id ~= 0 then
			tile_id = id
			log(string.format("911 app added (id 0x%08X), version %s", id, VERSION))
		elseif not warned["app"] then
			warned["app"] = true
			log("911 app not added yet: " .. tostring(err))
		end
		return
	end
	local hit = p.app_poll(tile_id :: number)
	if hit == false then
		-- The id is not in the phone's app table any more (the home was rebuilt,
		-- or the app was dropped): register again, or the tile stays dead for the
		-- rest of the session and pressing it does nothing at all.
		tile_id = nil
		tile_next_try = C.time.now + 2
		log("the 911 app id was lost (the phone home was rebuilt): adding the tile again")
		return
	end
	if type(hit) == "number" and hit > 0 then
		-- A finished call screen (sent/ended) must not swallow the tap: reset
		-- to idle first so the tile answers at once, as it does from idle.
		if call_state == "sent" or call_state == "ended" then set_state("idle") end
		if call_state == "idle" then start_call() end
	end
	if settings_tile_id == nil then
		if C.time.now < settings_tile_next_try then return end
		settings_tile_next_try = C.time.now + 5
		local icon: any = nil
		if type(g.picture_load) == "function" then
			local key = g.picture_load("@/assets/icon-shrike.png", "shrike_icon")
			if type(key) == "string" or type(key) == "number" then icon = key end
		end
		local id, err = p.app_add("shrike_panel", "Shrike", icon)
		if type(id) == "number" and id ~= 0 then
			settings_tile_id = id
			log(string.format("Shrike panel app added (id 0x%08X)", id))
		elseif not warned["panelapp"] then
			warned["panelapp"] = true
			log("Shrike panel app not added yet: " .. tostring(err))
		end
		return
	end
	local shit = p.app_poll(settings_tile_id :: number)
	if shit == false then
		settings_tile_id = nil
		settings_tile_next_try = C.time.now + 2
		log("the Shrike panel app id was lost (the phone home was rebuilt): adding the tile again")
		return
	end
	if type(shit) == "number" and shit > 0 then
		if call_state == "sent" or call_state == "ended" then set_state("idle") end
		if call_state == "idle" then
			settings_open = not settings_open
			settings_sel = 1
			settings_page = 1
			panel_page = 1
			unit_page = 1
			scene_sel = 1
			dispatch_prompt = false
			dispatch_note = nil
		end
	end
end

-- The "Tow Truck" contact (both ways of calling 911 have Contacts).
local function tow_contact_tick()
	if not OPT.tow then
		local g = vise.gameui
		if TOWK.contact ~= nil and type(g) == "table" and type(g.phone_contact_remove) == "function" then
			pcall(g.phone_contact_remove, TOWK.contact)
			TOWK.contact = nil
		end
		return
	end
	local g = vise.gameui
	if type(g) ~= "table" or type(g.phone_contact_add) ~= "function" or type(g.phone_contact_poll) ~= "function" then return end
	if TOWK.contact == nil then
		if C.time.now < TOWK.next_try then return end
		TOWK.next_try = C.time.now + 5
		local id, err = g.phone_contact_add("Tow Truck", "Roadside recovery")
		if type(id) == "number" and id ~= 0 then
			TOWK.contact = id
			log(string.format("Tow Truck contact added (id 0x%08X)", id))
		elseif not warned["towadd"] then
			warned["towadd"] = true
			log("Tow Truck contact not added yet: " .. tostring(err))
		end
		return
	end
	local hit = g.phone_contact_poll(TOWK.contact :: number)
	if type(hit) == "number" and hit ~= 0 then
		play(if T.call_tow() then "tow" else "busy")
	end
end

----------------------------------------------------------------------------
-- The call screen, drawn onto the phone's own display (as vise-apps does)
----------------------------------------------------------------------------

local ok_draw, Draw = pcall(require, "ui_kit_draw")
if not ok_draw or type(Draw) ~= "table" then Draw = nil end

local RT_W, RT_H = 690, 1206 -- the display size the game's phone apps use
local phone = { ent = nil :: string?, rt = -1, on = nil :: string?, was = -1, fails = 0, warm = 0,
	checked = -99.0 }
-- The default script render target is 0 in 1.0.2.1. The native that used to
-- report it (HUD::GET_DEFAULT_SCRIPT_RENDERTARGET_RENDER_ID) is a
-- constant-return stub in this build (VISE's validator), so the number is
-- taken as a constant instead of asking a stub every session.
local RENDER_DEFAULT = 0

local function rgb(r: number, g: number, b: number, a: number): { number }
	return { math.floor(r * 255 + 0.5), math.floor(g * 255 + 0.5), math.floor(b * 255 + 0.5), a }
end

-- The phone display's backdrop: a custom picture in the package, assets/
-- bg-shrike.jpg or bg-shrike.png (VISE's picture_load takes JPG/PNG up to
-- 2048 px a side), fills the screen under a dark scrim so the panel text keeps
-- its contrast; without it the plain dark fill is used. The picture is drawn
-- edge to edge (no aspect query is available for it), so author it in the
-- phone's portrait shape - like the shipped 768x1344 file. The lighter strip
-- on top covers only the clock and 5G row.
local bg_pic: any = nil
local bg_attempts = 0
local bg_next_try = 0.0
local bg_failed = false

local function panel_background(): any
	if bg_pic ~= nil then return bg_pic end
	if bg_failed or C.time.now < bg_next_try then return nil end
	bg_next_try = C.time.now + 5.0
	bg_attempts += 1
	local g = vise.gameui
	if type(g) == "table" and type(g.picture_load) == "function" then
		for _, ext in { "jpg", "png" } do
			local name = "shrike_bg_" .. ext
			local ok, key = pcall(g.picture_load, "@/assets/bg-shrike." .. ext, name)
			if ok and type(key) == "string" then
				bg_pic = { key = key, name = name }
				log("panel background loaded: assets/bg-shrike." .. ext)
				return bg_pic
			end
		end
	end
	if bg_attempts >= 3 then
		bg_failed = true
		log("panel background: assets/bg-shrike.jpg / .png not loaded (missing, or over VISE's 2048 px picture limit), using the plain panel")
	end
	return nil
end

local function draw_phone_base(w: number, h: number)
	local bg = panel_background()
	if bg ~= nil then
		Draw.image(bg, 0, 0, w, h, rgb(1, 1, 1, 1))
		-- Pure black at partial alpha only scales the picture down towards
		-- black; a tinted scrim lifted the blacks and turned it milky grey.
		Draw.rect(0, 0, w, h, rgb(0, 0, 0, 0.38))
	else
		Draw.rect(0, 0, w, h, rgb(0.07, 0.09, 0.12, 1))
	end
	Draw.rect(0, 0, w, 76, rgb(0.12, 0.16, 0.22, 0.6))
end

local function phone_entity(): string?
	local ped = me()
	if ped == nil then return nil end
	-- 1.0.2.1 model hashes are 64-bit (VISE: h->u64); reading them as u32 kept
	-- only the low half, so two models sharing it read as the same phone.
	local okm, model = call("MOBILE::_GET_MOBILE_PHONE_MODEL_FOR_PED", "h->u64", ped)
	for _, name in { "ENTITY::_GET_ENTITY_ATTACHED_TO_PED_RIGHT_HAND", "ENTITY::_GET_ENTITY_ATTACHED_TO_PED_LEFT_HAND" } do
		local ok, e = call(name, "h->h", ped)
		if ok and valid(e) then
			local ok2, m = call("ENTITY::GET_ENTITY_MODEL", "h->u64", e)
			if ok2 and okm and type(m) == "string" and type(model) == "string"
				and m ~= "0x0000000000000000" and m == model then
				return e
			end
		end
	end
	return nil
end

local function phone_detach()
	if phone.on ~= nil and valid(phone.on) then
		-- Give the display back - the target it had, or the default one when the
		-- game would not say: leaving our deallocated target bound is what makes
		-- the phone show nothing afterwards.
		local back = if phone.was > 0 then phone.was else 0
		call("GRAPHICS::_UPDATE_RENDER_TARGET_ON_ENTITY", "h,i32,i32->i32", phone.on, 0, back)
	end
	if phone.rt >= 0 then
		call("GRAPHICS::_DEALLOCATE_RENDER_TARGET", "i32->", phone.rt)
	end
	phone.rt, phone.on, phone.was, phone.warm, phone.ent = -1, nil, -1, 0, nil
end

local function phone_attach(): boolean
	if phone.rt >= 0 and phone.on ~= nil and valid(phone.on) then
		-- The phone object outlives the call: closing the phone and opening it
		-- again (or VISE re-registering the phone home) leaves the entity on
		-- another target while our state still says "attached", and then the
		-- screen draws into nothing. Check once a second and put it back.
		if C.time.now - phone.checked >= 1.0 then
			phone.checked = C.time.now
			local ok, now_rt = call("HUD::_GET_ENTITY_RENDER_TARGET_ID", "h,i32->i32", phone.on, 0)
			if ok and type(now_rt) == "number" and now_rt ~= phone.rt then
				if now_rt > 0 then phone.was = now_rt end
				call("GRAPHICS::_UPDATE_RENDER_TARGET_ON_ENTITY", "h,i32,i32->i32", phone.on, 0, phone.rt)
				log(string.format("the phone's display was on render target %d, not ours: put the call screen back", now_rt))
			end
		end
		return true
	end
	if phone.fails >= 3 then return false end
	local e = phone_entity()
	if e == nil then
		if not warned["callphone"] then
			warned["callphone"] = true
			log("the phone in the hand was not found: no call screen (the call still works by sound)")
		end
		return false
	end
	if phone.rt < 0 then
		local ok, id = call("GRAPHICS::_ALLOCATE_RENDER_TARGET", "i32,i32,i32,b->i32", RT_W, RT_H, 28, false)
		if not ok or type(id) ~= "number" or id < 0 then
			phone.fails += 1
			log("no render target for the phone's display (" .. tostring(id) .. "): no call screen")
			return false
		end
		phone.rt = id
	end
	if phone.on ~= e and phone.warm < 3 then
		phone.ent = e -- draw a few frames first, so the phone never shows an empty display
		return true
	end
	if phone.on ~= e then
		local ok, was = call("HUD::_GET_ENTITY_RENDER_TARGET_ID", "h,i32->i32", e, 0)
		phone.was = if ok and type(was) == "number" and was ~= phone.rt then was else -1
		call("GRAPHICS::_UPDATE_RENDER_TARGET_ON_ENTITY", "h,i32,i32->i32", e, 0, phone.rt)
		phone.on = e
		log("the call screen is on the phone's display (render target " .. phone.rt .. ")")
	end
	phone.ent = e
	return true
end

local function draw_call_screen(w: number, h: number)
	local fade = if call_state == "ended" then math.max(0, 1 - (C.time.now - state_at) / 1.2) else 1
	Draw.set_alpha(fade)
	draw_phone_base(w, h)
	Draw.text(game_time, 26, 22, { size = 30, color = rgb(1, 1, 1, 0.85) })
	Draw.text("5G", w - 26, 22, { size = 30, color = rgb(1, 1, 1, 0.85), align = "right" })
	local secs = math.max(0, math.floor(C.time.now - answered_at))
	local timer = string.format("%d:%02d", secs // 60, secs % 60)
	if not was_answered then
		Draw.round_rect(w * 0.5 - 62, 240, 124, 124, 62, rgb(0.80, 0.20, 0.22, 1))
		Draw.text("911", w * 0.5, 282, { size = 46, face = "bold", color = rgb(1, 1, 1, 1), align = "center" })
		Draw.text("911", w * 0.5, 400, { size = 36, face = "bold", color = rgb(1, 1, 1, 1), align = "center" })
		local dots = string.rep(".", 1 + math.floor((C.time.now * 2) % 3))
		Draw.text(if call_state == "ended" then "Call ended" else "Calling" .. dots, w * 0.5, 452,
			{ size = 32, color = rgb(0.75, 0.78, 0.85, 1), align = "center" })
	else
		Draw.text("911", w * 0.5, 60, { size = 40, face = "bold", color = rgb(1, 1, 1, 1), align = "center" })
		Draw.text(if call_state == "ended" then "Call ended" else "Connected  " .. timer, w * 0.5, 114,
			{ size = 30, color = rgb(0.55, 0.85, 0.6, 1), align = "center" })
		if call_state == "menu" or (call_state == "ended" and sent_svc == nil) then
			Draw.rect(w * 0.08, 190, w * 0.84, 104, rgb(1, 1, 1, 0.09))
			Draw.text("911, what's your emergency?", w * 0.5, 212,
				{ size = 30, color = rgb(1, 1, 1, 0.95), align = "center", wrap = w * 0.78 })
			local y = 320
			for i, key in MENU do
				local svc = service(key)
				local label = if svc ~= nil then svc.label else "Hang up"
				local sel = i == selected and call_state == "menu"
				Draw.round_rect(w * 0.08, y, w * 0.84, 92, 16, if sel then rgb(0.94, 0.94, 0.94, 1) else rgb(1, 1, 1, 0.10))
				local col = if sel then rgb(0.12, 0.12, 0.14, 1) else rgb(1, 1, 1, 1)
				local tcol = if svc == nil then (if sel then col else rgb(0.95, 0.35, 0.35, 1)) else col
				Draw.text(label, w * 0.14, y + 26, { size = 32, color = tcol })
				if svc ~= nil then
					Draw.text(svc.detail, w * 0.86, y + 31,
						{ size = 23, color = if sel then col else rgb(1, 1, 1, 0.6), align = "right" })
				end
				y += 106
			end
		elseif sent_svc ~= nil then
			local svc = sent_svc :: Service
			Draw.round_rect(w * 0.5 - 54, 360, 108, 108, 54, rgb(0.18, 0.55, 0.25, 1))
			Draw.text("OK", w * 0.5, 390, { size = 38, face = "bold", color = rgb(1, 1, 1, 1), align = "center" })
			local u = sent_unit
			local words = if u ~= nil and u.since >= state_at - 0.1 then svc.done
				else "Those units are already on their way to you."
			Draw.text(words, w * 0.5, 520,
				{ size = 30, color = rgb(1, 1, 1, 0.92), align = "center", wrap = w * 0.78 })
		end
	end
	Draw.round_rect(w * 0.5 - 70, h - 230, 140, 108, 54, rgb(0.85, 0.22, 0.22, 1))
	Draw.text("End", w * 0.5, h - 202, { size = 32, face = "bold", color = rgb(1, 1, 1, 1), align = "center" })
	Draw.set_alpha(1)
end

local function draw_settings_screen(w: number, h: number)
	Draw.set_alpha(1)
	draw_phone_base(w, h)
	Draw.text(game_time, 26, 22, { size = 30, color = rgb(1, 1, 1, 0.85) })
	Draw.text("5G", w - 26, 22, { size = 30, color = rgb(1, 1, 1, 0.85), align = "right" })
	-- The kit shows at most 360 sprites a frame (every glyph and every rect is
	-- one), shared with every other script, so the panel stays lean: flat rects,
	-- short strings, and the target picker replaces the page instead of sitting
	-- on top of a fully drawn page.
	if dispatch_prompt then
		local wp = waypoint_info()
		Draw.rect(0, 0, w, h, rgb(0.02, 0.03, 0.05, 0.82))
		Draw.rect(w * 0.08, 310, w * 0.84, 396, rgb(0.13, 0.16, 0.21, 1))
		Draw.text("Send police to", w * 0.5, 338, { size = 32, face = "bold", color = rgb(1, 1, 1, 1), align = "center" })
		local wp_scene = waypoint_scene()
		local rows = {
			{ label = "Your location", sub = "Come to you and follow you" },
			{ label = "Map waypoint",
				sub = if wp == nil then "No waypoint set"
					elseif wp_scene ~= nil then wp.label .. " - scene already active"
					elseif wp.reachable then wp.label .. " - search and fight"
					else wp.label .. " - no road, go on foot" },
		}
		local y = 404
		for i, row in rows do
			local sel = i == dispatch_sel
			Draw.rect(w * 0.12, y, w * 0.76, 96, if sel then rgb(0.32, 0.50, 0.72, 0.60) else rgb(1, 1, 1, 0.07))
			if sel then
				Draw.rect(w * 0.12, y, 6, 96, rgb(0.55, 0.80, 1.0, 1))
			end
			Draw.text(row.label, w * 0.17, y + 16, { size = 27, face = "bold", color = rgb(1, 1, 1, if sel then 1 else 0.92) })
			Draw.text(row.sub, w * 0.17, y + 56,
				{ size = 18, color = if sel then rgb(0.82, 0.90, 0.98, 0.98) else rgb(0.72, 0.76, 0.84, 0.95), max_width = w * 0.66 })
			y += 110
		end
		return
	end
	if panel_page == 4 then
		-- ABOUT page (opened from SETTINGS): package meta, no tabs so the top
		-- stays at three tabs.
		Draw.text("ABOUT SHRIKE", w * 0.5, 76, { size = 42, face = "bold", color = rgb(1, 1, 1, 1), align = "center" })
		Draw.text(About.tagline, w * 0.5, 150, { size = 21, color = rgb(0.80, 0.86, 0.94, 0.95), align = "center", wrap = w * 0.82 })
		Draw.rect(w * 0.06, 230, w * 0.88, 336, rgb(1, 1, 1, 0.07))
		-- Links are stored as full URLs in the manifest; the card shows them
		-- without the scheme so they fit the row width.
		local function link(s: string): string
			return (s:gsub("^https?://", ""))
		end
		local rows = {
			{ "VERSION", "v" .. VERSION },
			{ "AUTHOR", About.author },
			{ "LICENSE", About.license },
			{ "SOURCE", link(About.source or "") },
			{ "UPSTREAM", link(About.upstream or "") },
		}
		local y = 252
		for _, row in rows do
			Draw.text(row[1], w * 0.10, y, { size = 17, color = rgb(0.62, 0.72, 0.86, 1) })
			Draw.text(row[2], w * 0.10, y + 22, { size = 22, face = "bold", color = rgb(1, 1, 1, 0.95) })
			y += 62
		end
		Draw.rect(w * 0.06, 584, w * 0.88, 130, rgb(1, 1, 1, 0.05))
		Draw.text(About.note, w * 0.10, 604, { size = 19, color = rgb(0.82, 0.86, 0.93, 0.95), wrap = w * 0.80 })
		Draw.text("BACK to return", w * 0.5, 880, { size = 18, color = rgb(1, 1, 1, 0.42), align = "center" })
		Draw.text("v" .. VERSION, w * 0.5, 1024, { size = 18, color = rgb(1, 1, 1, 0.38), align = "center" })
		return
	end
	Draw.text("SHRIKE", w * 0.5, 76, { size = 42, face = "bold", color = rgb(1, 1, 1, 1), align = "center" })
	-- Three tabs: STATUS | SETTINGS | BETA (unstable features).
	for i, name in { "STATUS", "SETTINGS", "BETA" } do
		local x = w * (0.06 + (i - 1) * 0.30)
		local on = panel_page == i
		Draw.rect(x, 138, w * 0.28, 44, if on then rgb(0.32, 0.50, 0.72, 0.55) else rgb(1, 1, 1, 0.07))
		if on then
			Draw.rect(x, 178, w * 0.28, 4, rgb(0.55, 0.80, 1.0, 1))
		end
		Draw.text(name, x + w * 0.14, 149, { size = 22, face = "bold",
			color = if on then rgb(0.82, 0.93, 1, 1) else rgb(1, 1, 1, 0.58), align = "center" })
	end
	if panel_page == 1 then
		local scenes, units_total = status_rows()
		local n = #scenes
		scene_sel = math.clamp(scene_sel, 1, math.max(1, n))
		local sc = if n > 0 then scenes[scene_sel] else nil
		Draw.rect(w * 0.06, 202, w * 0.88, 132, rgb(1, 1, 1, 0.07))
		Draw.text("RESPONSE", w * 0.10, 216, { size = 21, color = rgb(0.62, 0.72, 0.86, 1) })
		Draw.text(string.format("%d SCENES   %d UNITS", n, units_total), w * 0.90, 216,
			{ size = 18, color = rgb(0.62, 0.72, 0.86, 1), align = "right" })
		if sc ~= nil then
			-- Scene switcher: LEFT/RIGHT moves between scenes, one scene's
			-- numbers and units are shown at a time.
			Draw.text("<", w * 0.10, 250, { size = 25, face = "bold", color = rgb(0.62, 0.78, 0.96, if n > 1 then 1 else 0.3) })
			Draw.text(string.format("%d/%d  %s", scene_sel, n, sc.label), w * 0.5, 250,
				{ size = 25, face = "bold", color = rgb(1, 1, 1, 0.95), align = "center" })
			Draw.text(">", w * 0.90, 250, { size = 25, face = "bold", color = rgb(0.62, 0.78, 0.96, if n > 1 then 1 else 0.3), align = "right" })
			-- Response tier instead of a raw heat number: five blocks filled to
			-- the director's current tier plus its name (the director's pressure
			-- is what actually decides the response). Five rects + a short label
			-- and the shooter count cost about the same sprites as the old line.
			local tier, tname = Dir.tier(sc.inc.director)
			local gold, dim = rgb(0.98, 0.78, 0.35, 1), rgb(1, 1, 1, 0.14)
			local bx, by, bw, bp = w * 0.10, 288, 20, 24
			for i = 1, 5 do
				Draw.rect(bx + (i - 1) * bp, by, bw, 22, if i <= tier then gold else dim)
			end
			local ev = C.cqb_evade
			local evading = ev ~= nil and type(ev.left) == "number" and ev.left > 0
			Draw.text(if evading then string.format("EVADING (%.0f s)", ev.left) else tname, bx + 5 * bp + 6, by + 1, { size = 20, face = "bold",
				color = if evading then rgb(0.98, 0.82, 0.45, 0.98)
					elseif tier == 0 then rgb(0.62, 0.68, 0.78, 0.9)
					elseif tier <= 2 then rgb(0.75, 0.88, 1.0, 0.98)
					elseif tier == 3 then rgb(0.98, 0.82, 0.45, 0.98)
					else rgb(1.0, 0.58, 0.5, 0.98) })
			Draw.text(if sc.shooters > 0 then string.format("%d SHOOTERS", sc.shooters) else string.format("%d UNITS", #sc.lines),
				w * 0.90, by + 1, { size = 20, color = rgb(0.75, 0.82, 0.92, 0.95), align = "right" })
		else
			Draw.text("No active scene", w * 0.5, 262, { size = 24, face = "bold", color = rgb(1, 1, 1, 0.85), align = "center" })
		end
		-- Four rows a page keeps the list inside the sprite budget even with a
		-- full escalation (lead + backup + SWAT + NOOSE + air + tank + autos).
		local U_TOP, U_BOT = 398, 766
		Draw.rect(w * 0.06, 350, w * 0.88, 430, rgb(1, 1, 1, 0.07))
		Draw.text("UNITS", w * 0.10, 362, { size = 20, color = rgb(0.62, 0.72, 0.86, 1) })
		local PER, PITCH = 4, 56
		local lines = if sc ~= nil then sc.lines else {}
		local pages = math.max(1, math.ceil(#lines / PER))
		unit_page = math.clamp(unit_page, 1, pages)
		local first = (unit_page - 1) * PER + 1
		Draw.text(string.format("PAGE %d/%d", unit_page, pages), w * 0.90, 362,
			{ size = 20, color = rgb(0.62, 0.72, 0.86, if pages > 1 then 1 else 0.7), align = "right" })
		if #lines == 0 then
			Draw.text("STANDBY", w * 0.5, 516, { size = 21, face = "bold", color = rgb(0.62, 0.72, 0.86, 1), align = "center" })
			Draw.text("No units out", w * 0.5, 550, { size = 28, face = "bold", color = rgb(1, 1, 1, 0.95), align = "center" })
			Draw.text("Listening for local incidents", w * 0.5, 596, { size = 21, color = rgb(0.72, 0.76, 0.84, 0.92), align = "center" })
			Draw.text("Call 911 or dispatch below", w * 0.5, 628, { size = 19, color = rgb(0.56, 0.61, 0.70, 0.9), align = "center" })
		else
			local last = math.min(first + PER - 1, #lines)
			local count = last - first + 1
			local y = U_TOP + math.floor(((U_BOT - U_TOP) - ((count - 1) * PITCH + 24)) / 2)
			for i = first, last do
				Draw.text(lines[i], w * 0.10, y, { size = 20, color = rgb(0.88, 0.91, 0.95, 0.95) })
				y += PITCH
			end
		end
		local wp = waypoint_info()
		local wp_scene = waypoint_scene()
		Draw.rect(w * 0.06, 796, w * 0.88, 100, rgb(1, 1, 1, 0.07))
		Draw.text("DISPATCH", w * 0.10, 806, { size = 20, color = rgb(0.62, 0.72, 0.86, 1) })
		Draw.text(if wp ~= nil then "Send to you or waypoint" else "Send police to you",
			w * 0.10, 836, { size = 22, face = "bold", color = rgb(1, 1, 1, 0.95) })
		Draw.text(if wp ~= nil then "Waypoint " .. wp.label .. (if wp_scene ~= nil then " (active)" elseif wp.reachable then "" else " (on foot)") else "No waypoint set",
			w * 0.10, 869, { size = 19, color = if wp == nil then rgb(0.6, 0.63, 0.7, 0.85) elseif wp_scene ~= nil then rgb(0.62, 0.92, 0.72, 0.98) elseif wp.reachable then rgb(0.75, 0.85, 0.98, 0.95) else rgb(0.98, 0.72, 0.5, 0.95) })
		if dispatch_note ~= nil then
			local col = if dispatch_note_ok == true then rgb(0.45, 0.88, 0.55, 0.98)
				elseif dispatch_note_ok == false then rgb(0.98, 0.55, 0.5, 0.98) else rgb(0.75, 0.78, 0.85, 0.95)
			Draw.text(dispatch_note :: string, w * 0.5, 910,
				{ size = 20, color = col, align = "center", max_width = w * 0.84 })
		end
	elseif panel_page == 2 then
		-- Settings are paged (6 rows a page) so the list, the selected row's
		-- detail and the pinned buttons never collide, and the sprite count
		-- stays well below the frame budget.
		local PER, ROW_H, ROW_PITCH, TOP = 6, 58, 68, 236
		local pages = math.max(1, math.ceil(#SETTINGS_ROWS / PER))
		if settings_sel <= #SETTINGS_ROWS then
			settings_page = math.ceil(settings_sel / PER)
		end
		settings_page = math.clamp(settings_page, 1, pages)
		Draw.text("ENTER toggles", w * 0.10, 204, { size = 18, color = rgb(1, 1, 1, 0.38) })
		Draw.text(string.format("PAGE %d/%d", settings_page, pages), w * 0.90, 204,
			{ size = 20, color = rgb(0.62, 0.72, 0.86, if pages > 1 then 1 else 0.7), align = "right" })
		local first = (settings_page - 1) * PER + 1
		local last = math.min(first + PER - 1, #SETTINGS_ROWS)
		local y = TOP
		for i = first, last do
			local row = SETTINGS_ROWS[i]
			local sel = i == settings_sel
			local on = (OPT :: any)[row.key] == true
			Draw.rect(w * 0.07, y, w * 0.86, ROW_H, if sel then rgb(0.32, 0.50, 0.72, 0.50) else rgb(1, 1, 1, 0.055))
			if sel then
				Draw.rect(w * 0.07, y, 5, ROW_H, rgb(0.55, 0.80, 1.0, 1))
			end
			Draw.text(row.label, w * 0.11, y + 15, { size = 22, face = if sel then "bold" else nil,
				color = if sel then rgb(1, 1, 1, 1) else rgb(0.90, 0.93, 0.97, 0.88) })
			Draw.text(if on then "ON" else "OFF", w * 0.89, y + 15,
				{ size = 21, face = "bold", color = if on then (if sel then rgb(0.58, 0.98, 0.72, 1) else rgb(0.46, 0.86, 0.60, 0.95))
					else (if sel then rgb(1.0, 0.58, 0.56, 1) else rgb(0.92, 0.48, 0.48, 0.95)), align = "right" })
			y += ROW_PITCH
		end
		local detail = "Reset all settings"
		local sel_row = SETTINGS_ROWS[settings_sel]
		if sel_row ~= nil then detail = sel_row.detail
		elseif settings_sel == SETTINGS_ABOUT then detail = "About Shrike - version, author, license, source" end
		Draw.rect(w * 0.07, 686, w * 0.86, 76, rgb(1, 1, 1, 0.045))
		Draw.text(detail, w * 0.5, 712,
			{ size = 20, color = rgb(0.72, 0.78, 0.88, 0.98), align = "center", max_width = w * 0.80 })
		local sel_reset = settings_sel == SETTINGS_RESET
		local sel_about = settings_sel == SETTINGS_ABOUT
		Draw.rect(w * 0.07, 792, w * 0.41, 58, if sel_reset then rgb(0.78, 0.32, 0.34, 0.45) else rgb(0.78, 0.32, 0.34, 0.16))
		if sel_reset then
			Draw.rect(w * 0.07, 792, 5, 58, rgb(1.0, 0.62, 0.60, 1))
		end
		Draw.text("Reset all settings", w * 0.275, 808, { size = 21, face = "bold",
			color = if sel_reset then rgb(1, 1, 1, 1) else rgb(0.95, 0.62, 0.60, 0.95), align = "center" })
		Draw.rect(w * 0.52, 792, w * 0.41, 58, if sel_about then rgb(0.32, 0.50, 0.72, 0.55) else rgb(1, 1, 1, 0.07))
		if sel_about then
			Draw.rect(w * 0.52, 792, 5, 58, rgb(0.55, 0.80, 1.0, 1))
		end
		Draw.text("About Shrike", w * 0.725, 808, { size = 22, face = "bold",
			color = if sel_about then rgb(1, 1, 1, 1) else rgb(0.86, 0.92, 0.98, 0.92), align = "center" })
	else
		-- BETA page: unstable features only.
		local ROW_H, ROW_PITCH, TOP = 52, 56, 232
		Draw.text("EXPERIMENTAL - MAY BE UNSTABLE", w * 0.5, 200,
			{ size = 18, color = rgb(0.98, 0.78, 0.35, 0.95), align = "center" })
		local y = TOP
		for i, row in BETA_ROWS do
			local sel = i == beta_sel
			local on = (OPT :: any)[row.key] == true
			Draw.rect(w * 0.07, y, w * 0.86, ROW_H, if sel then rgb(0.32, 0.50, 0.72, 0.50) else rgb(1, 1, 1, 0.055))
			if sel then
				Draw.rect(w * 0.07, y, 5, ROW_H, rgb(0.55, 0.80, 1.0, 1))
			end
			Draw.text(row.label, w * 0.11, y + 13, { size = 21, face = if sel then "bold" else nil,
				color = if sel then rgb(1, 1, 1, 1) else rgb(0.90, 0.93, 0.97, 0.88) })
			Draw.text(if on then "ON" else "OFF", w * 0.89, y + 13,
				{ size = 20, face = "bold", color = if on then (if sel then rgb(0.58, 0.98, 0.72, 1) else rgb(0.46, 0.86, 0.60, 0.95))
					else (if sel then rgb(1.0, 0.58, 0.56, 1) else rgb(0.92, 0.48, 0.48, 0.95)), align = "right" })
			y += ROW_PITCH
		end
		local sel_row = BETA_ROWS[beta_sel]
		Draw.text(if sel_row ~= nil then sel_row.detail else "", w * 0.5, 834,
			{ size = 19, color = rgb(0.66, 0.72, 0.82, 0.95), align = "center", max_width = w * 0.84 })
		Draw.text("Changes save at once", w * 0.5, 880,
			{ size = 18, color = rgb(1, 1, 1, 0.42), align = "center" })
	end
	-- Version line in the free strip at the bottom of the panel.
	Draw.text("v" .. VERSION, w * 0.5, 1024, { size = 18, color = rgb(1, 1, 1, 0.38), align = "center" })
end

local function call_draw(dt: number)
	if call_state == "idle" and not settings_open then
		if phone.on ~= nil or phone.rt >= 0 then phone_detach() end
		return
	end
	if Draw == nil then return end
	Draw.begin_frame(dt)
	Draw.set_screen(RT_W, RT_H)
	if phone_attach() then
		call("HUD::SET_TEXT_RENDER_ID", "i32->", phone.rt)
		local painter = if settings_open and call_state == "idle" then draw_settings_screen else draw_call_screen
		local ok, err = pcall(painter, Draw.width(), 1080)
		-- The kit drops sprites past 360 a frame (the game allows 400 for every
		-- script together): leave a line in the log if the panel gets close.
		local used = Draw.count()
		if used >= 320 and (sprite_warn_at == nil or C.time.now - sprite_warn_at >= 10.0) then
			sprite_warn_at = C.time.now
			log(string.format("phone UI drew %d sprites this frame (kit limit 360)", used))
		end
		call("HUD::SET_TEXT_RENDER_ID", "i32->", RENDER_DEFAULT)
		if ok and phone.on == nil then phone.warm += 1 end
		if not ok and not warned["calldraw"] then
			warned["calldraw"] = true
			log("drawing the call screen failed: " .. tostring(err))
		end
	end
	Draw.end_frame()
end
local function update_game_time()
	if call_state == "idle" and not settings_open then return end
	local ok_h, h = call("CLOCK::GET_CLOCK_HOURS", "->i32")
	local ok_m, m = call("CLOCK::GET_CLOCK_MINUTES", "->i32")
	game_time = if ok_h and ok_m and type(h) == "number" and type(m) == "number"
		then string.format("%02d:%02d", h, m) else ""
end

local function cleanup()
	settings_open = false
	dispatch_prompt = false
	dispatch_note = nil
	local g = vise.gameui
	if contact_id ~= nil and type(g) == "table" and type(g.phone_contact_remove) == "function" then
		pcall(g.phone_contact_remove, contact_id)
		contact_id = nil
	end
	if TOWK.contact ~= nil and type(g) == "table" and type(g.phone_contact_remove) == "function" then
		pcall(g.phone_contact_remove, TOWK.contact)
		TOWK.contact = nil
	end
end


U.app_tick = app_tick
U.contact_tick = contact_tick
U.call_tick = call_tick
U.tow_contact_tick = tow_contact_tick
U.call_draw = call_draw
U.phone_detach = phone_detach
U.update_game_time = update_game_time
U.cleanup = cleanup
U.start_call = start_call
U.is_calling = function() return call_state ~= "idle" end
return U
