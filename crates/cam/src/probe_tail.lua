    check_guard()
    if active() then error("TASTER NOCH AKTIV", 0) end
    for _, nr in ipairs({ 2134, 4001, 4003 }) do
        set(nr, keep[nr])
        verify(nr, keep[nr])
    end
    if guard.finish(inst, @WCS@) ~= true then error("FREIGABE FEHLGESCHLAGEN", 0) end
    end)
    if ok then
        mc.mcCntlSetLastError(inst, "SOLID JAK: G@WCS@ GESETZT UND GEPRUEFT")
        return
    end
    -- Auch ein Schreibfehler kann nach einer Teilaenderung gemeldet werden.
    -- Keine Bewegung zum Aufraeumen. Sperre bei jedem Fehler bestehen lassen.
    pcall(mc.mcCntlCycleStop, inst)
    local restored = true
    if locked and dirty then
        for _, nr in ipairs(order) do
            if not pcall(set, nr, old[nr]) then restored = false end
        end
        for _, nr in ipairs(order) do
            if not pcall(verify, nr, old[nr]) then restored = false end
        end
    end
    local state = restored and "ABBRUCH - MODI UND G@WCS@ PRUEFEN" or "G@WCS@ UNKLAR - BEARBEITUNG GESPERRT"
    mc.mcCntlSetLastError(inst, state .. ": " .. tostring(err))
end
