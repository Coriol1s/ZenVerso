-- Runs KOReader inside ZenVerso: same process layout as `reader.lua`, but the
-- screen is a shared memory file and touches arrive on an inherited socket.
-- Started by crates/verso/src/plugin_host.rs with KOReader's folder as the
-- working directory; KOReader's own files are never changed (KO_HOME points
-- its settings at ZenVerso's folder).
--
-- To the app:   "U x y w h mode" repaint, "R" ready, "G xpointer" / "N page"
--               the book's place, "X" finished.
-- From the app: "D x y", "M x y", "E x y" touch down/move/end, "Q" quit.
local env = os.getenv
local W, H, DPI = tonumber(env("ZEN_W")), tonumber(env("ZEN_H")), tonumber(env("ZEN_DPI"))
local COLOR, SOCK = env("ZEN_COLOR") == "1", tonumber(env("ZEN_FD"))
local PLUGIN, PLACE = env("ZEN_PLUGIN"), env("ZEN_PLACE")
local bit = require("bit")

package.path = "common/?.lua;frontend/?.lua;" .. package.path
package.cpath = "common/?.so;" .. package.cpath

local function send(msg)
    local ffi = require("ffi")
    ffi.C.send(SOCK, msg, #msg, 0x4000) -- MSG_NOSIGNAL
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
            -- The way KOReader's own Exit goes: the book saves and reports its
            -- place before the loop ends.
            local UIManager = require("ui/uimanager")
            for _, name in ipairs{ "apps/reader/readerui", "apps/filemanager/filemanager" } do
                local app = package.loaded[name]
                if app and app.instance then pcall(app.instance.onClose, app.instance) end
            end
            UIManager:quit(0)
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
        hasWifiToggle = no, hasWifiManager = no, canSuspend = no, canStandby = no, hasOTAUpdates = no,
        canRestart = no, canReboot = no, canPowerOff = no, hasExitOptions = no,
        needsScreenRefreshAfterResume = no, home_dir = env("ZEN_HOME") or "/mnt/us",
    }
    function Dev:init()
        local logger = require("logger")
        self.screen = require("ffi/framebuffer_zen"):new{ device = self, debug = logger.dbg }
        self.input = require("device/input"):new{ device = self, input = require("ffi/input_zen") }
        Generic.init(self)
    end
    function Dev:setDateTime() return false end
    -- The app keeps Wi-Fi up while this panel is open.
    function Dev:initNetworkManager(NetworkMgr)
        NetworkMgr.isWifiOn, NetworkMgr.isConnected = yes, yes
    end
    Dev:init()
    return Dev
end

-- A plugin's own menu, opened straight away.
local function pluginMenu(ui)
    local UIManager = require("ui/uimanager")
    local plugin = ui[PLUGIN]
    if not (plugin and plugin.addToMainMenu) then return false end
    local entries, items = {}, { icon = "appbar.tools" }
    local ok, err = pcall(plugin.addToMainMenu, plugin, entries)
    if not ok then require("logger").warn("plugin menu:", err) return false end
    for _, entry in pairs(entries) do items[#items + 1] = entry end
    if #items == 0 then return false end
    -- A single entry with its own list opens as that list.
    if #items == 1 and (items[1].sub_item_table or items[1].sub_item_table_func) then
        local sub = items[1].sub_item_table or items[1].sub_item_table_func()
        items = { icon = "appbar.tools" }
        for _, entry in ipairs(sub) do items[#items + 1] = entry end
    end
    local Screen = require("device").screen
    local box = require("ui/widget/container/centercontainer"):new{ ignore = "height", dimen = Screen:getSize() }
    local menu = require("ui/widget/touchmenu"):new{
        width = Screen:getWidth(), last_index = 1, tab_item_table = { items }, show_parent = box,
    }
    menu.close_callback = function() UIManager:close(box) end
    box[1] = menu
    UIManager:show(box)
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
