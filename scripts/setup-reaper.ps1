param([switch]$CheckOnly)
$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class MidiPorts {
    [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
    public struct Caps { public ushort manufacturer, product; public uint version; [MarshalAs(UnmanagedType.ByValTStr, SizeConst=32)] public string name; public ushort technology, voices, notes, channelMask; public uint support; }
    [DllImport("winmm.dll")] public static extern uint midiInGetNumDevs();
    [DllImport("winmm.dll")] public static extern uint midiOutGetNumDevs();
    [DllImport("winmm.dll", CharSet=CharSet.Unicode)] public static extern uint midiInGetDevCapsW(UIntPtr id, out Caps caps, uint size);
    [DllImport("winmm.dll", CharSet=CharSet.Unicode)] public static extern uint midiOutGetDevCapsW(UIntPtr id, out Caps caps, uint size);
}
'@
$inputs = @()
$outputs = @()
$size = [Runtime.InteropServices.Marshal]::SizeOf([type][MidiPorts+Caps])
for ($i = 0; $i -lt [MidiPorts]::midiInGetNumDevs(); $i++) {
    $caps = New-Object MidiPorts+Caps
    if ([MidiPorts]::midiInGetDevCapsW([UIntPtr]::new([uint64]$i), [ref]$caps, $size) -eq 0) { $inputs += $caps.name }
}
for ($i = 0; $i -lt [MidiPorts]::midiOutGetNumDevs(); $i++) {
    $caps = New-Object MidiPorts+Caps
    if ([MidiPorts]::midiOutGetDevCapsW([UIntPtr]::new([uint64]$i), [ref]$caps, $size) -eq 0) { $outputs += $caps.name }
}
Write-Host "MIDI inputs: $($inputs -join ', ')"
Write-Host "MIDI outputs: $($outputs -join ', ')"
$loopback = @($inputs | Where-Object { $outputs -contains $_ })
if ($loopback.Count -lt 2) { Write-Warning 'Fewer than two shared input/output ports found. Create two virtual ports with Windows MIDI Services Tools or loopMIDI; hardware ports may also appear in this list.' }
else { Write-Host "Shared ports (verify these are virtual loopback ports): $($loopback -join ', ')" }
$plugins = Join-Path $env:APPDATA 'REAPER\UserPlugins'
if (Test-Path $plugins) { Write-Host "REAPER UserPlugins: $plugins" } else { Write-Warning "REAPER UserPlugins not found: $plugins. Start REAPER once or locate its resource path." }

if (-not $CheckOnly) {
    $page = 'https://www.mossgrabers.de/Software/Reaper/Reaper.html'
    $html = (Invoke-WebRequest -UseBasicParsing $page).Content
    $match = [regex]::Match($html, 'DrivenByMoss4Reaper-[0-9.]+-Windows\.zip')
    if (-not $match.Success) { throw 'Could not find the latest Windows release on the DrivenByMoss site.' }
    $destination = Join-Path (Get-Location) ($match.Value -replace '\.zip$', '')
    if (Test-Path $destination) { throw "Destination already exists: $destination. Move it before downloading." }
    $zip = Join-Path ([IO.Path]::GetTempPath()) ([IO.Path]::GetRandomFileName() + '.zip')
    try {
        Invoke-WebRequest -UseBasicParsing -Uri ([Uri]::new([Uri]$page, $match.Value)) -OutFile $zip
        Expand-Archive -LiteralPath $zip -DestinationPath $destination
        Write-Host "Downloaded and extracted to $destination. Follow its installation manual for UserPlugins."
    } finally { Remove-Item -LiteralPath $zip -ErrorAction SilentlyContinue }
}
Write-Host @'
REAPER DrivenByMoss MCU checklist (REAPER 7.55+ for DrivenByMoss 26+):
- Create two Loopback Pair ports: GigKrew-to-DAW and DAW-to-GigKrew.
- In REAPER Audio -> MIDI Inputs: enable GigKrew-to-DAW (uncheck Include in All MIDI Inputs).
- In REAPER Audio -> MIDI Outputs: enable DAW-to-GigKrew (check Do not send reset messages).
- In REAPER DrivenByMoss Mackie MCU Configuration:
  - Midi Input 1 = GigKrew-to-DAW; Midi Output 1 = DAW-to-GigKrew
  - Display track names in 1st display = On
  - Main display = Mackie - 7 characters
  - VU meters = On (Mackie)
- In GigKrew: input = DAW-to-GigKrew; output = GigKrew-to-DAW.
'@
