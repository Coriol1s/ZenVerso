-- Runs KOReader inside ZenVerso: same process layout as `reader.lua`, but the
-- screen is a shared memory file and touches arrive on an inherited socket.
-- Started by crates/verso/src/zen/host.rs with KOReader's folder as the
-- working directory; KOReader's own files are never changed (KO_HOME points
-- its settings at ZenVerso's folder).
--
-- To the app:   "U x y w h mode" repaint, "R" ready, "G xpointer" / "N page"
--               the book's place, "B path" a book picked in a list, "X"
--               finished, "W" a plugin needs Wi-Fi.
-- From the app: "D x y", "M x y", "E x y" touch down/move/end, "Q" quit.
local env = os.getenv
local W, H, DPI = tonumber(env("ZEN_W")), tonumber(env("ZEN_H")), tonumber(env("ZEN_DPI"))
local COLOR, SOCK = env("ZEN_COLOR") == "1", tonumber(env("ZEN_FD"))
local PLUGIN, PLACE, MENU = env("ZEN_PLUGIN"), env("ZEN_PLACE"), env("ZEN_MENU")
local bit = require("bit")

package.path = "common/?.lua;frontend/?.lua;" .. package.path
package.cpath = "common/?.so;" .. package.cpath

local function send(msg)
    local ffi = require("ffi")
    ffi.C.send(SOCK, msg, #msg, 0x4000) -- MSG_NOSIGNAL
end

-- The way KOReader's own Exit goes: an open book saves and reports its place
-- before the loop ends.
local function leave()
    for _, name in ipairs{ "apps/reader/readerui", "apps/filemanager/filemanager" } do
        local app = package.loaded[name]
        if app and app.instance then pcall(app.instance.onClose, app.instance) end
    end
    require("ui/uimanager"):quit(0)
end

package.preload["ffi/framebuffer_zen"] = function()
    local ffi, BB = require("ffi"), require("ffi/blitbuffer")
    local C = ffi.C
    require("ffi/posix_h")
    local fb = {}
    function fb:init()
        local stride = W * (COLOR and 4 or 1)
        local fd = C.open(env("ZEN_FB"), C.O_RDWR)
        assert(fd >= 0, "cannot open the shared screen")
        local mem = C.mmap(nil, stride * H, bit.bor(C.PROT_READ, C.PROT_WRITE), C.MAP_SHARED, fd, 0)
        C.close(fd)
        assert(ffi.cast("intptr_t", mem) ~= C.MAP_FAILED, "cannot map the shared screen")
        self.bb = BB.new(W, H, COLOR and BB.TYPE_BBRGB32 or BB.TYPE_BB8, mem, stride, W)
        self.bb:fill(BB.COLOR_WHITE)
        self.dpi = DPI
        fb.parent.init(self)
    end
    local function update(mode)
        return function(self, x, y, w, h)
            x, y, w, h = self.bb:getBoundedRect(x or 0, y or 0, w or W, h or H)
            x, y, w, h = self.bb:getPhysicalRect(x, y, w, h)
            send(string.format("U %d %d %d %d %s", x, y, w, h, mode))
        end
    end
    fb.refreshFullImp, fb.refreshFlashPartialImp, fb.refreshFlashUIImp = update("full"), update("full"), update("full")
    fb.refreshPartialImp, fb.refreshNoMergePartialImp = update("page"), update("page")
    fb.refreshUIImp, fb.refreshNoMergeUIImp = update("ui"), update("ui")
    fb.refreshFastImp, fb.refreshA2Imp = update("fast"), update("fast")
    fb.refreshWaitForLastImp = function() end
    -- The app turns the screen; KOReader always sees it upright.
    fb.setRotationMode = function() end
    fb.close = function() end
    return require("ffi/framebuffer"):extend(fb)
end

package.preload["ffi/input_zen"] = function()
    local ffi, util = require("ffi"), require("ffi/util")
    local C = ffi.C
    require("ffi/posix_h")
    require("ffi/linux_input_h")
    local input = { is_ffi = true }
    local buf, pfd = ffi.new("char[512]"), ffi.new("struct pollfd[1]")
    function input.open() return true end
    input.close, input.closeAll = input.open, input.open
    local function events(kind, x, y)
        local sec, usec = util.gettime()
        local list, now = {}, { sec = sec, usec = usec }
        local function emit(t, c, v) list[#list + 1] = { type = t, code = c, value = v, time = now } end
        emit(C.EV_ABS, C.ABS_MT_SLOT, 0)
        if kind == "E" then
            emit(C.EV_ABS, C.ABS_MT_TRACKING_ID, -1)
        else
            if kind == "D" then emit(C.EV_ABS, C.ABS_MT_TRACKING_ID, 1) end
            emit(C.EV_ABS, C.ABS_MT_POSITION_X, x)
            emit(C.EV_ABS, C.ABS_MT_POSITION_Y, y)
        end
        emit(C.EV_SYN, C.SYN_REPORT, 0)
        return list
    end
    function input.waitForEvent(sec, usec)
        pfd[0].fd, pfd[0].events, pfd[0].revents = SOCK, C.POLLIN, 0
        local timeout = sec and math.ceil(sec * 1000 + (usec or 0) / 1000) or -1
        if C.poll(pfd, 1, timeout) <= 0 then return false, C.ETIME end
        local n = tonumber(C.recv(SOCK, buf, 512, 0))
        local kind, x, y = (n > 0 and ffi.string(buf, n) or "Q"):match("^(%u) ?(%d*) ?(%d*)")
        if kind == "Q" then
            leave()
            return false, C.ETIME
        end
        return true, events(kind, tonumber(x), tonumber(y))
    end
    return input
end

package.preload["device"] = function()
    local Generic = require("device/generic/device")
    local function yes() return true end
    local function no() return false end
    local Dev = Generic:extend{
        model = "ZenVerso", isKindle = env("ZEN_KINDLE") == "1" and yes or no,
        isTouchDevice = yes, hasMultitouch = no, hasKeys = no, hasKeyboard = no, hasDPad = no,
        hasEinkScreen = yes, hasColorScreen = COLOR and yes or no, hasFrontlight = no,
        hasWifiToggle = yes, hasWifiManager = no, canSuspend = no, canStandby = no, hasOTAUpdates = no,
        canRestart = no, canReboot = no, canPowerOff = no, hasExitOptions = no,
        needsScreenRefreshAfterResume = no, home_dir = env("ZEN_HOME") or "/mnt/us",
    }
    function Dev:init()
        local logger = require("logger")
        self.screen = require("ffi/framebuffer_zen"):new{ device = self, debug = logger.dbg }
        self.input = require("device/input"):new{ device = self, input = require("ffi/input_zen") }
        Generic.init(self)
        if self:isKindle() then
            self.powerd.getCapacityHW = function()
                local pipe = io.popen("lipc-get-prop com.lab126.powerd battLevel 2>/dev/null")
                local level = pipe and tonumber(pipe:read("*l") or "")
                if pipe then pipe:close() end
                return level or 0
            end
        end
    end
    function Dev:setDateTime() return false end
    -- The app owns Wi-Fi: it is asked to turn it on, and plugins wait until a
    -- name resolves, so none starts its download on a dead connection.
    function Dev:initNetworkManager(NetworkMgr)
        function NetworkMgr:isConnected() return self:hasDefaultRoute() == true end
        NetworkMgr.isWifiOn = NetworkMgr.isConnected
        function NetworkMgr:turnOnWifi(done) -- luacheck: ignore
            send("W")
            if done then done() end
            return true
        end
        function NetworkMgr:turnOffWifi(done) if done then done() end end -- luacheck: ignore
        local settings = G_reader_settings -- luacheck: ignore
        -- Asked for by tapping the plugin: no second question.
        if settings:hasNot("wifi_enable_action") then settings:saveSetting("wifi_enable_action", "turn_on") end
        settings:saveSetting("wifi_disable_action", "leave_on")
        -- Connected a moment before names resolve: give it that moment.
        local online = NetworkMgr.canResolveHostnames
        function NetworkMgr:canResolveHostnames()
            for try = 1, 6 do
                if online(self) then return true end
                if try == 6 or not self:isConnected() then return false end
                require("ffi/util").usleep(500000)
            end
        end
    end
    Dev:init()
    return Dev
end

local function showMenu(items)
    local UIManager = require("ui/uimanager")
    items.icon = "appbar.tools"
    local Screen = require("device").screen
    local box = require("ui/widget/container/centercontainer"):new{ ignore = "height", dimen = Screen:getSize() }
    local menu = require("ui/widget/touchmenu"):new{
        width = Screen:getWidth(), last_index = 1, tab_item_table = { items }, show_parent = box,
    }
    menu.close_callback = function() UIManager:close(box) end
    box[1] = menu
    UIManager:show(box)
end

-- Where KOReader's menu puts everything, after the reader's own order file:
-- a line per entry with tab, menu inside it, id, title and plugin.
local function writeLayout(ui)
    if not ui.menu then return end
    local owner = {}
    for _, widget in ipairs(ui.menu.registered_widgets or {}) do
        local items = {}
        local folder = type(widget.path) == "string" and widget.path:match("([^/]+)%.koplugin/?$")
        if folder and pcall(widget.addToMainMenu, widget, items) then
            for id in pairs(items) do owner[id] = folder end
        end
    end
    ui.menu:setUpdateItemTable()
    local lines = {}
    local function add(tab, inside, item)
        local text = item.text_func and item.text_func() or item.text
        if not (item.id and type(text) == "string") then return end
        text = text:gsub("^" .. require("ui/menusorter").orphaned_prefix, "")
        local line = { tab, inside, item.id, text, owner[item.id] or "" }
        for i, part in ipairs(line) do line[i] = tostring(part):gsub("[\t\n]", " ") end
        lines[#lines + 1] = table.concat(line, "\t")
        if not owner[item.id] and type(item.sub_item_table) == "table" then
            for _, sub in ipairs(item.sub_item_table) do pcall(add, tab, inside == "" and item.id or inside, sub) end
        end
    end
    for _, tab in ipairs(ui.menu.tab_item_table or {}) do
        for _, item in ipairs(tab) do pcall(add, tab.id or "", "", item) end
    end
    local function save(name, list)
        local path = env("KO_HOME") .. "/" .. name
        local file = io.open(path .. ".new", "w")
        if file then
            file:write(table.concat(list, "\n"), "\n")
            file:close()
            os.rename(path .. ".new", path)
        end
    end
    -- What a button can do: KOReader keeps its list of actions to itself.
    local Dispatcher = require("dispatcher")
    Dispatcher:init()
    local actions = {}
    for i = 1, 30 do
        local name, value = debug.getupvalue(Dispatcher.registerAction, i)
        if not name then break end
        if name == "settingsList" then
            for id, action in pairs(value) do
                local usable = action.category == "none" and action.condition ~= false
                    and not (action.reader or action.rolling or action.paging)
                if usable and type(action.title) == "string" then
                    actions[#actions + 1] = id .. "\t" .. action.title:gsub("[\t\n]", " ")
                end
            end
        end
    end
    table.sort(actions)
    save("actions.tsv", actions)
    save("menu.tsv", lines)
end

-- One of KOReader's actions. One that shows nothing is over at once.
local function runAction(id)
    local UIManager = require("ui/uimanager")
    local Dispatcher = require("dispatcher")
    Dispatcher:init()
    local ok, err = pcall(Dispatcher.execute, Dispatcher, { [id] = true })
    if not ok then require("logger").warn("action", id, err) end
    UIManager:scheduleIn(2, function()
        if #UIManager._window_stack <= 1 then leave() end
    end)
end

-- One entry of KOReader's own menu, opened as a tap on it would.
local function menuEntry(ui)
    local items = {}
    for _, widget in ipairs(ui.menu and ui.menu.registered_widgets or {}) do
        pcall(widget.addToMainMenu, widget, items)
    end
    local entry = items[MENU]
    if not entry then return false end
    local sub = entry.sub_item_table or (entry.sub_item_table_func and entry.sub_item_table_func())
    if sub then
        showMenu(sub)
    elseif entry.callback then
        entry.callback()
    else
        return false
    end
    return true
end

-- A plugin's own menu, opened straight away.
local function pluginMenu(ui)
    local plugin = ui[PLUGIN]
    if not (plugin and plugin.addToMainMenu) then return false end
    local entries, items = {}, { icon = "appbar.tools" }
    local ok, err = pcall(plugin.addToMainMenu, plugin, entries)
    if not ok then require("logger").warn("plugin menu:", err) return false end
    for _, entry in pairs(entries) do items[#items + 1] = entry end
    if #items == 0 then return false end
    -- A single entry opens as a tap on it would.
    if #items == 1 and items[1].callback and not (items[1].sub_item_table or items[1].sub_item_table_func) then
        require("ui/uimanager"):nextTick(items[1].callback)
        return true
    end
    if #items == 1 and (items[1].sub_item_table or items[1].sub_item_table_func) then
        local sub = items[1].sub_item_table or items[1].sub_item_table_func()
        items = { icon = "appbar.tools" }
        for _, entry in ipairs(sub) do items[#items + 1] = entry end
    end
    showMenu(items)
    return true
end

local function reportPlace(ui)
    if ui.rolling then send("G " .. tostring(ui.rolling:getLastProgress() or "")) end
    if ui.paging then send("N " .. tostring(ui.paging:getLastProgress() or 1)) end
end

-- reader.lua runs unchanged; the first loop turn is where a book or the file
-- list exists, so the bridge starts there.
package.preload["zen_bridge"] = function()
    local UIManager = require("ui/uimanager")
    local run = UIManager.run
    UIManager.run = function(self, ...)
        self:scheduleIn(0.1, function()
            local ReaderUI = package.loaded["apps/reader/readerui"]
            local ui = ReaderUI and ReaderUI.instance
            if ui then
                if PLACE and ui.rolling and PLACE:sub(1, 1) == "/" then
                    pcall(ui.rolling.onGotoXPointer, ui.rolling, PLACE)
                elseif PLACE and ui.paging and tonumber(PLACE) then
                    pcall(ui.paging.onGotoPage, ui.paging, tonumber(PLACE))
                end
                local close = ui.onClose
                ui.onClose = function(me, ...) reportPlace(me) return close(me, ...) end
            else
                local FM = package.loaded["apps/filemanager/filemanager"]
                ui = FM and FM.instance
                -- A book picked from any list opens in the app's reader.
                local Reader = require("apps/reader/readerui")
                Reader.showReader = function(_, file)
                    send("B " .. require("ffi/util").realpath(file))
                    leave()
                end
            end
            if env("ZEN_LAYOUT") then
                local ok, err = pcall(writeLayout, ui)
                if not ok then require("logger").warn("menu layout:", err) end
                return leave()
            end
            if env("ZEN_ACTION") and ui then runAction(env("ZEN_ACTION")) end
            if MENU and ui then
                local ok, shown = pcall(menuEntry, ui)
                if not (ok and shown) then
                    require("logger").warn("menu entry", MENU, shown)
                    self:show(require("ui/widget/infomessage"):new{ text = "There's nothing here yet." })
                end
            end
            if PLUGIN and ui and not pluginMenu(ui) then
                self:show(require("ui/widget/infomessage"):new{ text = PLUGIN .. ": this plugin has no menu here. Open it from KOReader's own menu." })
            end
            send("R")
        end)
        return run(self, ...)
    end
    return true
end
local realrequire = require
function require(name) -- luacheck: ignore
    if name == "pluginloader" and not package.loaded[name] then
        -- ZenVerso is ZenOS here: a second one would take over this panel.
        local off = G_reader_settings:readSetting("plugins_disabled", {}) -- luacheck: ignore
        off.zenos, off.zen_ui = true, true
        G_reader_settings:saveSetting("plugins_disabled", off) -- luacheck: ignore
        -- KOReader adds its data folder's plugins only while no list is set.
        local ours = env("KO_HOME") .. "/plugins/"
        local extra = G_reader_settings:readSetting("extra_plugin_paths") or {} -- luacheck: ignore
        if type(extra) == "string" then extra = { extra } end
        local listed = false
        for _, path in ipairs(extra) do listed = listed or path == ours end
        if not listed then extra[#extra + 1] = ours end
        G_reader_settings:saveSetting("extra_plugin_paths", extra) -- luacheck: ignore
    end
    local m = realrequire(name)
    if name == "ui/uimanager" and not package.loaded["zen_bridge"] then
        package.loaded["zen_bridge"] = true
        package.preload["zen_bridge"]()
    end
    return m
end

arg = { [0] = "reader.lua", env("ZEN_BOOK") or env("ZEN_HOME") } -- luacheck: ignore
local exit = os.exit
os.exit = function(...) send("X") exit(...) end -- luacheck: ignore
local ok, err = pcall(dofile, "reader.lua")
if not ok then io.stderr:write(tostring(err), "\n") send("X") exit(1) end
