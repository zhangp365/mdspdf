$ErrorActionPreference = "Stop"
$root = "C:\mdspdf-clean"
$app = "C:\mdspdf-app"
New-Item -ItemType Directory -Force $app | Out-Null
Copy-Item "$root\mdspdf.exe" "$app\mdspdf.exe" -Force
$report = "$root\windows-sandbox-clean-env.json"

python "$root\m3_clean_env.py" `
  --binary "$app\mdspdf.exe" `
  --pandoc-archive "$root\pandoc-3.10-windows-x86_64.zip" `
  --sample-pdf "$root\probe.pdf" `
  --env-level "windows_sandbox_offline" `
  --report "$report"
