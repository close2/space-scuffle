# A virtual sound card from its maker's own site (VB-Audio, donationware, no account), for this throw-away computer alone.
$ErrorActionPreference = 'Continue'; $PSStyle.OutputRendering = 'PlainText'
$t = Join-Path $env:RUNNER_TEMP 'vbcable'; New-Item -ItemType Directory -Force $t | Out-Null
foreach ($n in 46, 45) {
  $u = "https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack$n.zip"
  try { Invoke-WebRequest $u -OutFile "$t\p.zip" -ErrorAction Stop; "from $u"; break } catch { "no $u : $($_.Exception.Message)" }
}
(Get-FileHash "$t\p.zip").Hash; Expand-Archive "$t\p.zip" "$t\p" -Force
$store = New-Object Security.Cryptography.X509Certificates.X509Store 'TrustedPublisher', 'LocalMachine'; $store.Open('ReadWrite')
foreach ($f in Get-ChildItem "$t\p\*win10*.cat", "$t\p\VBCABLE_Setup_x64.exe") {
  $s = Get-AuthenticodeSignature $f; "$($f.Name): $($s.Status), $($s.SignerCertificate.Subject)"; if ($s.Status -eq 'Valid') { $store.Add($s.SignerCertificate) }
}
$store.Close()
Start-Service AudioEndpointBuilder, Audiosrv
$p = Start-Process "$t\p\VBCABLE_Setup_x64.exe" -ArgumentList '-i', '-h' -WorkingDirectory "$t\p" -PassThru
if (-not $p.WaitForExit(90000)) { 'the setup still runs after 90 s'; $p.Kill() } else { "setup ended with $($p.ExitCode)" }
Start-Sleep 5
if (-not (Get-PnpDevice -Class MEDIA -ErrorAction SilentlyContinue)) { 'none yet: with pnputil'; pnputil /add-driver "$t\p\vbMmeCable64_win10.inf" /install; Start-Sleep 5 }
Restart-Service Audiosrv -Force; Start-Sleep 3
Get-Service Audiosrv, AudioEndpointBuilder | Format-Table Name, Status, StartType -AutoSize | Out-String
Get-PnpDevice -Class MEDIA, AudioEndpoint -ErrorAction SilentlyContinue | Format-Table Status, Class, FriendlyName, InstanceId -AutoSize | Out-String -Width 200
