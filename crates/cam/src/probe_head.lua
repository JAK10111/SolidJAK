
function m@MACRO@()
    local inst = mc.mcGetInstance()
    local t = {}

    -- Profilvertrag in solidjak/ANTASTEN.md. Keine Freigabe anhand von Sollwert oder Zeit.
    local guard = rawget(_G, "solidjak_probe_guard")
    local locked = false
    local old = {}
    local order = {}
    local dirty = false
    local function check_guard()
        if type(guard) ~= "table" or type(guard.ready) ~= "function"
            or guard.ready(inst) ~= true then
            error("KEINE BESTAETIGUNG FUER STILLSTAND UND TASTERPRUEFUNG - GESPERRT", 0)
        end
    end
    local function run(code)
        if code ~= "M5" then check_guard() end
        local rc = mc.mcCntlGcodeExecuteWait(inst, code)
        if rc ~= mc.MERROR_NOERROR then error("G-CODE NICHT AUSGEFUEHRT: " .. code, 0) end
    end
    local function get(nr)
        local v, rc = mc.mcCntlGetPoundVar(inst, nr)
        if rc ~= mc.MERROR_NOERROR or type(v) ~= "number" or v ~= v or math.abs(v) == math.huge then error("VARIABLE NICHT LESBAR: " .. nr, 0) end
        return v
    end
    local function set(nr, v)
        if v ~= v or math.abs(v) == math.huge then error("UNGUELTIGER WERT", 0) end
        local rc = mc.mcCntlSetPoundVar(inst, nr, v)
        if rc ~= mc.MERROR_NOERROR then error("NULLPUNKT NICHT GESCHRIEBEN: " .. nr, 0) end
    end
    -- LIEGT DAS TASTER-SIGNAL AN? (AELTERE MACH4-VERSIONEN NENNEN ES DIGITIZE)
    local signal = mc.ISIG_PROBE or mc.ISIG_DIGITIZE
    local function active()
        if signal == nil then error("PROBE-SIGNAL GIBT ES IN DIESER MACH4-VERSION NICHT", 0) end
        local h, rc = mc.mcSignalGetHandle(inst, signal)
        if rc ~= mc.MERROR_NOERROR then error("PROBE-SIGNAL IN MACH4 NICHT EINGERICHTET", 0) end
        local v, status = mc.mcSignalGetState(h)
        if status ~= mc.MERROR_NOERROR or (v ~= 0 and v ~= 1 and v ~= false and v ~= true) then
            error("TASTERSIGNAL NICHT LESBAR", 0)
        end
        return v == 1 or v == true
    end
    -- VORSICHTIG FAHREN: BERUEHRT DER TASTER ETWAS, ABBRUCH
    local function go(name, axis, to)
        if active() then error("TASTER IST SCHON AUSGELOEST", 0) end
        run(string.format("G90 G31 %s%.4f F@FEED@", name, to))
        if active() or math.abs(get(5060 + axis) - to) > 0.02 or math.abs(get(5040 + axis) - to) > 0.02 then error("UNTERWEGS ANGESTOSSEN (ACHSE " .. name .. ")", 0) end
    end
    -- MESSEN: SUCHEN, 1 MM ZURUECK, LANGSAM MESSEN, 1 MM ZURUECK
    local function touch(name, axis, dist)
        if active() then error("TASTER IST SCHON AUSGELOEST", 0) end
        local dir = 1
        if dist < 0 then dir = -1 end
        local origin = get(5040 + axis)
        local to = origin + dist
        run(string.format("G90 G31 %s%.4f F@FEED@", name, to))
        local hit = get(5060 + axis)
        if not active() or math.abs(get(5040 + axis) - hit) > 0.1 or (hit - origin) * dir <= 0 or (to - hit) * dir < 0.02 then error("NICHTS BERUEHRT (ACHSE " .. name .. ")", 0) end
        run(string.format("G90 G1 %s%.4f F@FEED@", name, hit - dir))
        run("G4 P0.3")
        if active() then error("TASTER LOEST NICHT", 0) end
        local first = hit
        to = hit + dir
        run(string.format("G90 G31 %s%.4f F@SLOW@", name, to))
        hit = get(5060 + axis)
        if not active() or math.abs(get(5040 + axis) - hit) > 0.1 or math.abs(hit - first) > 0.1 then error("BEIM MESSEN NICHTS BERUEHRT (ACHSE " .. name .. ")", 0) end
        run(string.format("G90 G1 %s%.4f F@FEED@", name, hit - dir))
        run("G4 P0.3")
        if active() then error("TASTER LOEST NICHT", 0) end
        return hit
    end

    local function snapshot(nr)
        old[nr] = get(nr)
        order[#order + 1] = nr
        return old[nr]
    end
    local function verify(nr, expected)
        if math.abs(get(nr) - expected) > 0.0001 then
            error("NULLPUNKT NICHT BESTAETIGT: " .. nr, 0)
        end
    end
    local keep = {}
    local ok, err = pcall(function()
    run("M5")
    check_guard()
    if type(guard.begin) ~= "function" or type(guard.finish) ~= "function"
        or guard.begin(inst, @WCS@) ~= true then
        error("BEARBEITUNGSSPERRE FEHLT", 0)
    end
    locked = true
    if active() then error("TASTER IST SCHON AUSGELOEST", 0) end
    for _, nr in ipairs({ 2134, 4001, 4003 }) do keep[nr] = get(nr) end
    run("G21 G17 G40 G94 G90 G@WCS@")
    local start = { get(5041), get(5042), get(5043) }
