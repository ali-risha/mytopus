# Checks on your computer what the automatic tests on GitHub check, see .github\workflows\ci.yml.
# What doesn't depend on each other runs at the same time.
#
#   powershell -ExecutionPolicy Bypass -File scripts\check.ps1
#
# If something is missing on your computer, its tests are left out, and the last lines say so.

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$folder = Join-Path ([IO.Path]::GetTempPath()) "mytopus-check-$([guid]::NewGuid())"
$desktop = Test-Path "$root\desktop\Cargo.toml"
$failed = [Collections.ArrayList]@()
$leftOut = [Collections.ArrayList]@()

$variables = @{
    # Never your real memory, and never the keychain of your computer.
    MYTOPUS_KEYSTORE = 'file'
    MYTOPUS_USER_HOME = "$folder\user"
    MYTOPUS_HOME = "$folder\home"
    MYTOPUS_BRAIN = "$folder\brain"
    # Otherwise Python prints in the old character set of this Windows.
    PYTHONIOENCODING = 'utf-8'
}

function Find-Program($name) {
    Get-Command $name -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty Path
}

# Starts one part and doesn't wait for it.
function Start-Part($name, $program, $arguments) {
    $start = New-Object Diagnostics.ProcessStartInfo $program, $arguments
    $start.WorkingDirectory = $root
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.StandardOutputEncoding = [Text.Encoding]::UTF8
    $start.StandardErrorEncoding = [Text.Encoding]::UTF8
    foreach ($key in $variables.Keys) { $start.EnvironmentVariables[$key] = $variables[$key] }
    $process = [Diagnostics.Process]::Start($start)
    # Both are read at the same time, otherwise a part that prints a lot would wait forever.
    @{
        Name = $name
        Process = $process
        Output = $process.StandardOutput.ReadToEndAsync()
        Errors = $process.StandardError.ReadToEndAsync()
    }
}

# Waits for one part, and says and gives back whether it is fine.
function Wait-Part($part) {
    $part.Process.WaitForExit()
    $part.Text = $part.Errors.Result + $part.Output.Result
    if ($part.Process.ExitCode -eq 0) {
        $seconds = [int]($part.Process.ExitTime - $part.Process.StartTime).TotalSeconds
        Write-Host "ok      $($part.Name) ($seconds s)"
        return $true
    }
    Write-Host "FAILED  $($part.Name)"
    [void]$failed.Add($part)
    return $false
}

try {
    $quick = @(Start-Part 'Format' cargo 'fmt --all --check')
    if ($desktop) {
        $quick += Start-Part 'Format of the desktop app' cargo 'fmt --manifest-path desktop/Cargo.toml --all --check'
    }
    if ($deny = Find-Program cargo-deny) {
        $quick += Start-Part 'Libraries' $deny '--locked check --hide-inclusion-graph'
        if ($desktop) {
            $quick += Start-Part 'Libraries of the desktop app' $deny `
                '--locked --manifest-path desktop/Cargo.toml check --hide-inclusion-graph'
        }
    } else {
        [void]$leftOut.Add('Libraries. For these you need cargo-deny: cargo install --locked cargo-deny')
    }

    # It plays the servers in the tests of the storage.
    if (-not $env:MYTOPUS_TEST_RCLONE) {
        if ($rclone = Find-Program rclone) {
            $variables.MYTOPUS_TEST_RCLONE = $rclone
        } else {
            [void]$leftOut.Add('Storage with real servers. For these tests you need rclone: https://rclone.org/downloads/')
        }
    }

    if (-not $env:MYTOPUS_TEST_PYTHON) {
        [void]$leftOut.Add('The official library for tools (MCP). crates\cli\tests\official\README.md says what you need for these tests.')
    }
    [void]$leftOut.Add('Opening a copy without Mytopus. CONTRIBUTING.md says how to test it.')

    $clippy = Start-Part 'Clippy' cargo 'clippy --workspace --all-targets --locked -- -D warnings'
    foreach ($part in $quick + $clippy) { [void](Wait-Part $part) }

    if (Wait-Part (Start-Part 'Build the tests' cargo 'test --workspace --locked --no-run')) {
        $tests = Start-Part 'Tests' cargo 'test --workspace --locked'

        $python = "$root\.venv\Scripts\python.exe"
        if (-not (Test-Path $python)) { $python = Find-Program python }
        if (-not $python -or -not (& { & $python -c 'import playwright, pytest; print(1)' 2>$null })) {
            [void]$leftOut.Add('Screens. ui\README.md says what you need for these tests.')
        } elseif (Wait-Part (Start-Part 'Build the program for the screens' cargo 'build --workspace --example try_the_screens --locked')) {
            $screens = Start-Part 'Screens' $python '-m pytest ui/tests -rs'
            if (Wait-Part $screens) {
                foreach ($skipped in [regex]::Matches($screens.Text, '(?m)^SKIPPED \[\d+\] (.*?)\r?$')) {
                    [void]$leftOut.Add("Screens: $($skipped.Groups[1].Value)")
                }
            }
        }
        [void](Wait-Part $tests)
    }
} finally {
    if (Test-Path $folder) { Remove-Item $folder -Recurse -Force }
}

foreach ($part in $failed) { "`n######## $($part.Name) ########"; $part.Text }
$fine = 'Everything is fine.'
if ($leftOut.Count) {
    "`nNot checked on this computer:"
    $leftOut | ForEach-Object { "  $_" }
    $fine = 'Everything else is fine.'
}
if ($failed.Count) {
    "`nSomething failed, see above."
    exit 1
}
"`n$fine"
