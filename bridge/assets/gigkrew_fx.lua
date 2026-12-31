local function quote(s)
  return '"' .. s:gsub('[%z\1-\31\\"]', function(c)
    local escapes = { ['\\'] = '\\\\', ['"'] = '\\"', ['\n'] = '\\n', ['\r'] = '\\r', ['\t'] = '\\t' }
    return escapes[c] or string.format('\\u%04x', c:byte())
  end) .. '"'
end

local function fail(message)
  return '{"ok":false,"error":' .. quote(message) .. '}'
end

local function execute(command)
  local args = {}
  for part in (command .. '|'):gmatch('(.-)|') do args[#args + 1] = part end
  if args[1] == 'ping' and #args == 1 then return '{"ok":true,"v":1}' end
  local counts = { list_fx = 2, list_params = 3, set_param = 5, set_bypass = 4 }
  if counts[args[1]] ~= #args then return fail('Unknown or malformed command') end
  local function index(n)
    local s = args[n]
    if not s or not s:match('^%d+$') then return nil end
    return tonumber(s)
  end
  local track_index = index(2)
  if not track_index then return fail('Invalid track index') end
  local track
  if track_index == 0 then track = reaper.GetMasterTrack(0)
  else track = reaper.GetTrack(0, track_index - 1) end
  if not track then return fail('Track not found') end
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
