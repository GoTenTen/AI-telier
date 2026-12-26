# Puts the Ai-telier's previous version back when the app no longer opens.
# Same renaming as `swap` in src/update.rs: done twice, it changes nothing.
param([string]$Folder = (Join-Path $PSScriptRoot '..\target\release'), [switch]$NoOpen)
$ErrorActionPreference = 'Stop'
try {
    if (-not (Test-Path -LiteralPath $Folder)) { Write-Output "L'Ai-telier n'a pas été compilé ici."; exit 1 }
    $Folder = (Resolve-Path -LiteralPath $Folder).ProviderPath
    $exe = Join-Path $Folder 'Ai-telier.exe'
    $kept = Get-ChildItem -LiteralPath $Folder -Filter 'Ai-telier.old-*.exe' | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (-not $kept) { Write-Output "Aucune version d'avant n'est gardée."; exit 1 }

    # Only the ones of this folder, whatever they were renamed to since.
    $running = @(Get-Process | Where-Object { $_.Path -and (Split-Path $_.Path) -eq $Folder -and (Split-Path $_.Path -Leaf) -like 'Ai-telier*.exe' })
    if ($running.Count) {
        Write-Output "L'Ai-telier est encore ouvert. Le fermer arrête ses sessions ; leur travail est gardé."
        if ((Read-Host 'Tape O puis Entrée pour le fermer') -ne 'O') { Write-Output 'Rien n''a été changé.'; exit 1 }
        $running | Stop-Process -Force -ErrorAction SilentlyContinue
        $running | Wait-Process -Timeout 15 -ErrorAction SilentlyContinue
    }

    $aside = $null
    if (Test-Path -LiteralPath $exe) {
        $aside = Join-Path $Folder ('Ai-telier.old-' + [guid]::NewGuid().ToString('N').Substring(0, 8) + '.exe')
        Move-Item -LiteralPath $exe -Destination $aside
    }
    try { Move-Item -LiteralPath $kept.FullName -Destination $exe }
    catch { if ($aside) { Move-Item -LiteralPath $aside -Destination $exe }; throw }
    Write-Output "C'est fait : la version du $($kept.LastWriteTime.ToString('dd/MM à HH:mm')) est remise. Relance ce fichier pour revenir à l'autre."
    if (-not $NoOpen) { Start-Process -FilePath $exe }
} catch {
    Write-Output "Rien n'a pu être fait : $_"
    exit 1
}
