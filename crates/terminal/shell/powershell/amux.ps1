# amux runs this after PowerShell reads the person's profile. It wraps the
# prompt so the terminal learns where each prompt and command starts and
# ends (OSC 133) and which folder the shell is in (OSC 7).
if (-not $global:__amuxIntegrated) {
    $global:__amuxIntegrated = $true
    $global:__amuxFirst = $true
    $global:__amuxPrompt = $function:prompt

    function global:__amuxEncode([string]$text) {
        $bytes = [System.Text.Encoding]::UTF8.GetBytes($text)
        $out = [System.Text.StringBuilder]::new()
        foreach ($b in $bytes) {
            $c = [char]$b
            if (($b -lt 128) -and ([char]::IsLetterOrDigit($c) -or '-._~/'.Contains($c))) {
                [void]$out.Append($c)
            } else {
                [void]$out.Append(('%{0:X2}' -f $b))
            }
        }
        $out.ToString()
    }

    function global:prompt {
        # Read both before anything here runs a command.
        $ok = $?
        $code = $global:LASTEXITCODE
        $esc = [char]27
        $bel = [char]7
        $marks = ''
        if (-not $global:__amuxFirst) {
            $exit = if ($ok) { 0 } elseif ($code) { $code } else { 1 }
            $marks += "$esc]133;D;$exit$bel"
        }
        $global:__amuxFirst = $false
        # PowerShell draws no prompt again after a resize.
        $marks += "$esc]133;A;redraw=0$bel"
        $location = $executionContext.SessionState.Path.CurrentLocation
        if ($location.Provider.Name -eq 'FileSystem') {
            $path = '/' + ($location.ProviderPath -replace '\\', '/')
            $marks += "$esc]7;file://$env:COMPUTERNAME$(__amuxEncode $path)$bel"
        }
        $text = if ($global:__amuxPrompt) { & $global:__amuxPrompt } else { "PS $location> " }
        $global:LASTEXITCODE = $code
        "$marks$text$esc]133;B$bel"
    }

    # The command line, as PSReadLine hands it over to be run. Its history
    # handler would not do: it is not asked about a line run twice running.
    if (Test-Path Function:\PSConsoleHostReadLine) {
        $global:__amuxReadLine = $function:PSConsoleHostReadLine
        function global:PSConsoleHostReadLine {
            $line = & $global:__amuxReadLine
            if ("$line".Trim()) {
                [Console]::Write("$([char]27)]133;C;cmdline_url=$(__amuxEncode $line)$([char]7)")
            }
            $line
        }
    }
}
