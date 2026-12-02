local root = debug.getinfo(1, "S").source:sub(2):match("^(.*)/[^/]+$")
local binary = (os.getenv("CARGO_HOME") or os.getenv("HOME") .. "/.cargo") .. "/bin/quicktranslate"
local log = hs.logger.new("quicktranslate")
local worker
local ready = false
local busy = false
local output = ""

local function startWorker()
    output = ""
    local current
    current = hs.task.new(binary, function(code)
        worker, ready, busy = nil, false, false
        if code ~= 0 then hs.alert.show("LingoKey: the translation service stopped unexpectedly") end
    end, function(task, stdout, stderr)
        if stderr ~= "" then log.i(stderr) end
        if not task or worker ~= current then return true end
        output = output .. stdout
        while true do
            local newline = output:find("\n", 1, true)
            if not newline then break end
            local status = output:sub(1, newline - 1)
            output = output:sub(newline + 1)
            local block, characters = status:match("^chunk_translated (%d+) (%d+)$")
            if status == "ready" then
                ready = true
            elseif status == "chrome_starting" then
                hs.alert.show("Starting Chrome…")
            elseif block then
                hs.alert.show("Block " .. block .. " translated (" .. characters .. " characters).")
            elseif status == "ok" then
                busy = false
                hs.alert.show("Translation copied")
            elseif status == "error" then
                busy = false
                hs.alert.show("LingoKey: translation failed")
            end
        end
        return true
    end, {"--hammerspoon"})
    worker = current
    if not worker or not worker:setWorkingDirectory(root) or not worker:start() then
        worker = nil
        hs.alert.show("LingoKey: run cargo install --path .")
        return false
    end
    return true
end

local function translateSelection()
    if not worker and not startWorker() then return end
    if not ready then
        hs.alert.show("LingoKey: starting up, try again shortly")
        return
    end
    if busy then return end
    busy = true
    local current = worker
    hs.pasteboard.callbackWhenChanged(0.7, function(changed)
        if worker ~= current or not ready then return end
        if changed then
            worker:setInput(tostring(hs.pasteboard.changeCount()) .. "\n")
        else
            busy = false
            hs.alert.show("LingoKey: no text copied")
        end
    end)
    hs.eventtap.keyStroke({"cmd"}, "c", 0)
end

-- Copy the selection after the shortcut key is released.
local hotkey = hs.hotkey.bind({"cmd"}, "\\", nil, translateSelection)
if hotkey then
    startWorker()
else
    log.e("Could not bind Command + backslash")
end

local previousShutdown = hs.shutdownCallback
hs.shutdownCallback = function()
    if worker then worker:closeInput() end
    if previousShutdown then previousShutdown() end
end
