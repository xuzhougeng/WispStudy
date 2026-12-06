# Launch only the interpreter needed by this call.
$ErrorActionPreference = 'Stop'
$utf8 = [Text.UTF8Encoding]::new($false)
$OutputEncoding = [Console]::InputEncoding = [Console]::OutputEncoding = $utf8
$scriptPath = $null
try {
    $json = [Console]::In.ReadToEnd()
    $call = ConvertFrom-Json -InputObject $json
    $language = ([string]$call.language).Trim().ToLowerInvariant()
    if ($language -eq 'python') {
        # Keep pip validation, the selected Python environment and script handling in one place.
        $python = $env:WISP_PYTHON
        try { $json | & $python (Join-Path $PSScriptRoot 'run.py') }
        catch { throw "无法启动 Python（$python）。请在「设置 › 自定义 › 插件 › Python 与 R」中指定 python.exe。" }
        if ($LASTEXITCODE -eq 9009) { throw "找不到可用的 Python 3。请在「设置 › 自定义 › 插件 › Python 与 R」中指定 python.exe。" }
        exit $LASTEXITCODE
    }

    Set-Location -LiteralPath $env:WISP_WORK_DIR
    if ($language -eq 'r') {
        $r = $env:WISP_RSCRIPT
        # UCRT calls the UTF-8 locale .UTF-8; C.UTF-8 inherited from a Unix shell is invalid on Windows.
        if ($env:LC_ALL -eq 'C.UTF-8') { $env:LC_ALL = '.UTF-8' }
        if ($env:WISP_TOOL -eq 'install_packages') {
            $packages = @($call.packages)
            foreach ($name in $packages) {
                if ($name -isnot [string] -or [string]::IsNullOrWhiteSpace($name)) { throw 'packages 里要填写 R 包名。' }
            }
            $packages = @($packages | ForEach-Object { $_.Trim() })
            & $r --encoding=UTF-8 (Join-Path $PSScriptRoot 'runtime.R') @packages
            exit $LASTEXITCODE
        }
    } elseif ($language -ne 'shell' -or $env:WISP_TOOL -eq 'install_packages') {
        throw '请检查 language 参数。运行代码支持 python、r 和 shell，装包支持 python 和 r。'
    }
    if ($call.code -isnot [string] -or [string]::IsNullOrWhiteSpace($call.code)) { throw 'code 是空的，没有可以运行的代码。' }

    $runs = [IO.Directory]::CreateDirectory((Join-Path $env:WISP_WORK_DIR '.runs'))
    # A cancelled process may have left its script behind.
    Get-ChildItem -LiteralPath $runs.FullName -File -Filter 'run-*' |
        Where-Object LastWriteTimeUtc -lt ([DateTime]::UtcNow.AddDays(-1)) |
        Remove-Item -ErrorAction SilentlyContinue
    if ($language -eq 'r') {
        $scriptPath = Join-Path $runs.FullName "run-$PID.R"
        $setup = 'source(file.path(Sys.getenv("WISP_PLUGIN_DIR"), "runtime.R"), encoding="UTF-8")'
        [IO.File]::WriteAllText($scriptPath, $setup + [Environment]::NewLine + $call.code, $utf8)
        & $r --encoding=UTF-8 $scriptPath
    } else {
        $scriptPath = Join-Path $runs.FullName "run-$PID.ps1"
        # The BOM is needed for non-ASCII source under Windows PowerShell 5.1.
        $status = 'if (-not $?) { if ($LASTEXITCODE) { exit $LASTEXITCODE }; exit 1 }'
        [IO.File]::WriteAllText($scriptPath, $call.code + [Environment]::NewLine + $status, [Text.Encoding]::UTF8)
        & "$PSHOME\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File $scriptPath
    }
    exit $LASTEXITCODE
} catch [System.Management.Automation.CommandNotFoundException], [System.Management.Automation.ApplicationFailedException] {
    if ($language -eq 'r') { [Console]::Error.WriteLine("无法启动 R（$r）。请在「设置 › 自定义 › 插件 › Python 与 R」中指定 Rscript.exe。") }
    else { [Console]::Error.WriteLine($_.Exception.Message) }
    exit 2
} catch {
    [Console]::Error.WriteLine($_.Exception.Message)
    exit 2
} finally {
    if ($scriptPath) { Remove-Item -LiteralPath $scriptPath -ErrorAction SilentlyContinue }
}
