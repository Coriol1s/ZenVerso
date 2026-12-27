-- Wi-Fi networks for ZenVerso (crates/verso/src/zen/network.rs), asked the way
-- KOReader and ZenOS ask Amazon's wifid. Run by KOReader's LuaJIT from its folder:
--   scan            prints "connected saved secured signal name", tab separated
--   connect, forget the name on the first line of the input
--   join            the name, then the password (empty for an open network)
package.path = "common/?.lua;frontend/?.lua;" .. package.path
package.cpath = "common/?.so;libs/?.so;/usr/lib/lua/?.so;" .. package.cpath
pcall(dofile, "setupkoenv.lua")
local WIFID = "com.lab126.wifid"
local function fail(why) io.stderr:write(tostring(why), "\n") os.exit(1) end

local function open()
    local ok, lipc = pcall(require, "libopenlipclua")
    local handle = ok and lipc.open_no_name()
    return handle or fail("the Wi-Fi service isn't available")
end
local function sleep(seconds) require("ffi/util").usleep(seconds * 1e6) end

-- Reads a list property, or sends `fill`'s record to it.
local function list(property, fill)
    local handle = open()
    local input = handle:new_hasharray()
    if fill then input:add_hash() fill(input) end
    local ok, result = pcall(handle.access_hash_property, handle, WIFID, property, input)
    local records = ok and result and result:to_table() or {}
    if ok and result then result:destroy() end
    input:destroy()
    handle:close()
    if not ok then fail(result) end
    return records
end
local function set(property, value)
    local handle = open()
    local setter = type(value) == "number" and handle.set_int_property or handle.set_string_property
    local ok, err = pcall(setter, handle, WIFID, property, value)
    handle:close()
    return ok, err
end
local function saved(name)
    for _, profile in ipairs(list("profileData")) do
        if profile.essid == name then return profile end
    end
end
local function current()
    local handle = open()
    local ok, state = pcall(handle.get_string_property, handle, WIFID, "cmState")
    handle:close()
    local profile = ok and state == "CONNECTED" and list("currentEssid")[1]
    return profile and profile.essid
end
local function connect(name)
    local profile = saved(name) or fail("that network isn't saved")
    local ok, err = set("cmConnect", tostring(profile.netid or name))
    if not ok then fail(err) end
    for _ = 1, 40 do
        if current() == name then return end
        sleep(0.5)
    end
    fail("couldn't connect to " .. name .. ". Check the password, or move closer")
end
local function forget(name)
    local profile = saved(name)
    if not profile then return end
    if not (profile.netid and set("deleteProfile", tonumber(profile.netid))) then set("deleteProfile", name) end
    for _ = 1, 20 do
        if not saved(name) then return end
        sleep(0.1)
    end
    fail("couldn't forget " .. name)
end

local command = arg[1]
if command == "scan" then
    set("scan", "")
    sleep(4)
    local here, known = current(), {}
    for _, profile in ipairs(list("profileData")) do known[profile.essid or ""] = true end
    for _, n in ipairs(list("scanList")) do
        local flags, max = tostring(n.key_mgmt or ""), tonumber(n.signal_max) or 0
        local secured = flags:find("WPA") or flags:find("SAE") or flags:find("WEP") or n.secured == "yes"
        local signal = max > 0 and math.floor((tonumber(n.signal) or 0) * 100 / max) or 0
        print(table.concat({ n.essid == here and 1 or 0, known[n.essid] and 1 or 0, secured and 1 or 0,
            signal, tostring(n.essid or "") }, "\t"))
    end
else
    local name = io.read("*l") or fail("no network named")
    if command == "connect" then
        connect(name)
    elseif command == "forget" then
        forget(name)
    elseif command == "join" then
        local password = io.read("*l") or ""
        forget(name)
        list("createProfile", function(record)
            record:put_string(0, "essid", name)
            record:put_string(0, "secured", password ~= "" and "yes" or "no")
            if password ~= "" then
                record:put_string(0, "psk", password)
                record:put_int(0, "store_nw_user_pref", 0) -- keeps it off Amazon's servers
            end
        end)
        sleep(1)
        connect(name)
    else
        fail("unknown command")
    end
end
