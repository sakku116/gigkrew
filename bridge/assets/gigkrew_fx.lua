local function quote(s)
  return '"' .. s:gsub('[%z\1-\31\\"]', function(c)
    local escapes = { ['\\'] = '\\\\', ['"'] = '\\"', ['\n'] = '\\n', ['\r'] = '\\r', ['\t'] = '\\t' }
    return escapes[c] or string.format('\\u%04x', c:byte())
  end) .. '"'
end

local function fail(message)
  return '{"ok":false,"error":' .. quote(message) .. '}'
end

local MAX_VOLUME = 3.9810717055
local OK = '{"ok":true}'

local function output_count()
  return math.min(1024, reaper.GetNumAudioOutputs())
end

local function output_label(chan, stereo)
  local function channel_name(i)
    local name = i < output_count() and reaper.GetOutputChannelName(i)
    return name and name ~= '' and name or ('Output ' .. (i + 1))
  end
  local name = channel_name(chan)
  return stereo and (name .. ' / ' .. channel_name(chan + 1)) or name
end

local function output_fields(chan, stereo)
  return string.format('"dst_chan":%d,"stereo":%s,"label":%s', chan, tostring(stereo), quote(output_label(chan, stereo)))
end

local function list_hw_outputs()
  local items = {}
  local count = output_count()
  for chan = 0, count - 2, 2 do items[#items + 1] = '{' .. output_fields(chan, true) .. '}' end
  for chan = 0, count - 1 do items[#items + 1] = '{' .. output_fields(chan, false) .. '}' end
  return '{"ok":true,"hw_outputs":[' .. table.concat(items, ',') .. ']}'
end

local function list_routing(track, master)
  local function list(cat)
    local items = {}
    for i = 0, reaper.GetTrackNumSends(track, cat) - 1 do
      local function get(key) return reaper.GetTrackSendInfo_Value(track, cat, i, key) end
      local vol = get('D_VOL')
      local norm = (math.max(0, math.min(MAX_VOLUME, vol)) / MAX_VOLUME)^0.25
      local db = 'null'
      if vol > 0 then
        local tenths = 200 * math.log(vol, 10)
        db = tenths < 0 and math.ceil(tenths - 0.5) or math.floor(tenths + 0.5)
      end
      local fields = string.format('"index":%d,"volume_norm":%.9g,"db_tenths":%s,"pan":%.9g,"mute":%s,"mode":%d', i, norm, db, get('D_PAN'), tostring(get('B_MUTE') ~= 0), get('I_SENDMODE'))
      if cat == 0 then
        local dest = get('P_DESTTRACK')
        local _, name = reaper.GetTrackName(dest)
        fields = fields .. string.format(',"dest_track":%d,"dest_name":%s', reaper.GetMediaTrackInfo_Value(dest, 'IP_TRACKNUMBER'), quote(name))
      else
        local dst = get('I_DSTCHAN')
        fields = fields .. ',' .. output_fields(dst & 1023, (dst & 1024) == 0)
      end
      items[#items + 1] = '{' .. fields .. '}'
    end
    return table.concat(items, ',')
  end
  local master_send = not master and reaper.GetMediaTrackInfo_Value(track, 'B_MAINSEND') ~= 0
  return '{"ok":true,"master_send":' .. tostring(master_send) .. ',"sends":[' .. (master and '' or list(0)) .. '],"hw_outputs":[' .. list(1) .. ']}'
end

local function edit_routing(label, apply)
  reaper.Undo_BeginBlock()
  local applied = apply()
  reaper.Undo_EndBlock(label, -1)
  return applied and OK or fail('REAPER could not change routing')
end

local function inject_track_chunk_line(target, line)
  local ok, chunk = reaper.GetTrackStateChunk(target, '', false)
  if not ok or not chunk or not chunk:match('^<TRACK') then return false end
  local head, tail = chunk:match('^([^\r\n]+\r?\n)(.*)$')
  if not head then return false end
  return reaper.SetTrackStateChunk(target, head .. line .. '\n' .. tail, false)
end

local function add_route(track, track_index, dest, dst_chan, mode)
  return edit_routing(dest and 'GigKrew: Add send' or 'GigKrew: Add hardware output', function()
    if dest then
      local line = string.format('AUXRECV %d %d 0 0 0 0 0 0 0 -1.000 0 -1', track_index - 1, mode)
      return inject_track_chunk_line(dest, line)
    end
    local line = string.format('HWOUT %d %d 0 0 0 0 0 -1:U -1', dst_chan, mode)
    if inject_track_chunk_line(track, line) then return true end
    -- Master track fallback: mute immediately before clearing gain if state chunk is unavailable.
    local i = reaper.CreateTrackSend(track, nil)
    if i < 0 then return false end
    if reaper.SetTrackSendInfo_Value(track, 1, i, 'B_MUTE', 1)
      and reaper.SetTrackSendInfo_Value(track, 1, i, 'D_VOL', 0)
      and reaper.SetTrackSendInfo_Value(track, 1, i, 'I_SENDMODE', mode)
      and reaper.SetTrackSendInfo_Value(track, 1, i, 'I_DSTCHAN', dst_chan) then
      return true
    end
    reaper.RemoveTrackSend(track, 1, i)
    return false
  end)
end

local function valid_mode(mode)
  return mode == 0 or mode == 1 or mode == 3
end

local function get_track(i)
  if i == 0 then return reaper.GetMasterTrack(0) end
  if i <= reaper.CountTracks(0) then return reaper.GetTrack(0, i - 1) end
end

local function execute(command)
  local args = {}
  for part in (command .. '|'):gmatch('(.-)|') do args[#args + 1] = part end
  local cmd = args[1]
  if cmd == 'ping' and #args == 1 then return '{"ok":true,"v":2}' end
  if cmd == 'list_hw_outputs' and #args == 1 then return list_hw_outputs() end
  local counts = { list_fx = 2, list_params = 3, set_param = 5, set_bypass = 4,
    list_routing = 2, set_master_send = 3, add_send = 4, add_hw_output = 5,
    set_send = 6, remove_send = 4, open_fx = 3, fx_gr = 3, eq_bands = 3, set_eq_band = 5, set_eq_type = 5 }
  if counts[cmd] ~= #args then return fail('Unknown or malformed command') end
  local function index(n)
    local s = args[n]
    if not s or not s:match('^%d+$') then return nil end
    return tonumber(s)
  end
  local track_index = index(2)
  if not track_index then return fail('Invalid track index') end
  local track = get_track(track_index)
  if not track then return fail('Track not found') end
  local master = track_index == 0
  if cmd == 'list_routing' then return list_routing(track, master) end
  if cmd == 'set_master_send' then
    if master then return fail('Master has no parent send') end
    local enabled = index(3)
    if enabled ~= 0 and enabled ~= 1 then return fail('Invalid enabled value') end
    return edit_routing('GigKrew: Set master send', function()
      return reaper.SetMediaTrackInfo_Value(track, 'B_MAINSEND', enabled)
    end)
  end
  if cmd == 'add_send' then
    local dest_index, mode = index(3), index(4)
    if master or not dest_index or dest_index == 0 or dest_index == track_index then return fail('Invalid send destination') end
    if not valid_mode(mode) then return fail('Invalid send mode') end
    local dest = get_track(dest_index)
    if not dest then return fail('Destination track not found') end
    return add_route(track, track_index, dest, nil, mode)
  end
  if cmd == 'add_hw_output' then
    local chan, stereo, mode = index(3), index(4), index(5)
    if not valid_mode(mode) then return fail('Invalid send mode') end
    if not chan or (stereo ~= 0 and stereo ~= 1) or chan >= output_count() - stereo then return fail('Invalid hardware output') end
    return add_route(track, track_index, nil, chan | (stereo == 0 and 1024 or 0), mode)
  end
  if cmd == 'set_send' or cmd == 'remove_send' then
    local cat, i = index(3), index(4)
    if (cat ~= 0 and cat ~= 1) or (master and cat == 0) then return fail('Invalid send category') end
    if not i or i >= reaper.GetTrackNumSends(track, cat) then return fail('Send not found') end
    if cmd == 'remove_send' then
      return edit_routing('GigKrew: Remove route', function() return reaper.RemoveTrackSend(track, cat, i) end)
    end
    local field, value = args[5], tonumber(args[6])
    local key
    if field == 'vol' and value and value >= 0 and value <= 1 then
      key, value = 'D_VOL', MAX_VOLUME * value^4
    elseif field == 'pan' and value and value >= -1 and value <= 1 then
      key = 'D_PAN'
    elseif field == 'mute' and (value == 0 or value == 1) then
      key = 'B_MUTE'
    elseif field == 'mode' and valid_mode(value) then
      key = 'I_SENDMODE'
    else
      return fail('Invalid send value')
    end
    return reaper.SetTrackSendInfo_Value(track, cat, i, key, value) and OK or fail('REAPER could not change routing')
  end
  local fx_count = reaper.TrackFX_GetCount(track)
  if args[1] == 'list_fx' then
    local items = {}
    for i = 0, fx_count - 1 do
      local _, name = reaper.TrackFX_GetFXName(track, i, '')
      items[#items + 1] = string.format('{"index":%d,"name":%s,"enabled":%s,"offline":%s,"param_count":%d}', i, quote(name), tostring(reaper.TrackFX_GetEnabled(track, i)), tostring(reaper.TrackFX_GetOffline(track, i)), reaper.TrackFX_GetNumParams(track, i))
    end
    return '{"ok":true,"fx":[' .. table.concat(items, ',') .. ']}'
  end
  local fx = index(3)
  if not fx or fx >= fx_count then return fail('FX not found') end
  if cmd == 'open_fx' then
    reaper.TrackFX_Show(track, fx, 3)
    return OK
  end
  if cmd == 'fx_gr' then
    local ok, value = reaper.TrackFX_GetNamedConfigParm(track, fx, 'gain_reduction_dB')
    local gr = ok and tonumber(value)
    return '{"ok":true,"gr_db":' .. (gr and math.abs(gr) < math.huge and string.format('%.9g', gr) or 'null') .. '}'
  end
  if cmd == 'eq_bands' then
    local enabled, types = {}, {}
    for i = 0, 31 do
      local ok, value = reaper.TrackFX_GetNamedConfigParm(track, fx, 'BANDENABLED' .. i)
      if not ok then break end
      enabled[#enabled + 1] = value == '1' and 'true' or 'false'
      local tok, tval = reaper.TrackFX_GetNamedConfigParm(track, fx, 'BANDTYPE' .. i)
      local tnum = tok and tonumber(tval)
      types[#types + 1] = (tnum and tnum >= 0 and tnum <= 10) and tostring(math.floor(tnum)) or 'null'
    end
    return '{"ok":true,"enabled":[' .. table.concat(enabled, ',') .. '],"types":[' .. table.concat(types, ',') .. ']}'
  end
  if cmd == 'set_eq_band' then
    local band, enabled = index(4), index(5)
    if not band or band > 31 or (enabled ~= 0 and enabled ~= 1) then return fail('Invalid band value') end
    local ok = reaper.TrackFX_SetNamedConfigParm(track, fx, 'BANDENABLED' .. band, tostring(enabled))
    if not ok then return fail('REAPER could not update EQ band') end
    return '{"ok":true,"enabled":' .. (enabled == 1 and 'true' or 'false') .. '}'
  end
  if cmd == 'set_eq_type' then
    local band, band_type = index(4), index(5)
    if not band or band > 31 or not band_type or band_type > 10 then return fail('Invalid band type') end
    local ok = reaper.TrackFX_SetNamedConfigParm(track, fx, 'BANDTYPE' .. band, tostring(band_type))
    if not ok then return fail('REAPER could not update EQ band type') end
    return '{"ok":true,"band_type":' .. tostring(band_type) .. '}'
  end
  local param_count = reaper.TrackFX_GetNumParams(track, fx)
  if args[1] == 'list_params' then
    local items = {}
    for i = 0, param_count - 1 do
      local _, name = reaper.TrackFX_GetParamName(track, fx, i, '')
      local _, display = reaper.TrackFX_GetFormattedParamValue(track, fx, i, '')
      items[#items + 1] = string.format('{"index":%d,"name":%s,"value":%.9g,"display":%s}', i, quote(name), reaper.TrackFX_GetParamNormalized(track, fx, i), quote(display))
    end
    return '{"ok":true,"params":[' .. table.concat(items, ',') .. ']}'
  end
  if args[1] == 'set_bypass' then
    if args[4] ~= '0' and args[4] ~= '1' then return fail('Invalid enabled value') end
    local enabled = args[4] == '1'
    reaper.TrackFX_SetEnabled(track, fx, enabled)
    return '{"ok":true,"enabled":' .. tostring(reaper.TrackFX_GetEnabled(track, fx)) .. '}'
  end
  local param = index(4)
  local value = tonumber(args[5])
  if not param or param >= param_count then return fail('Parameter not found') end
  if not value or value ~= value or value == math.huge or value == -math.huge then return fail('Invalid value') end
  value = math.max(0, math.min(1, value))
  reaper.TrackFX_SetParamNormalized(track, fx, param, value)
  local _, display = reaper.TrackFX_GetFormattedParamValue(track, fx, param, '')
  return string.format('{"ok":true,"value":%.9g,"display":%s}', reaper.TrackFX_GetParamNormalized(track, fx, param), quote(display))
end

reaper.SetExtState('gigkrew', 'res', execute(reaper.GetExtState('gigkrew', 'cmd')), false)
