# amux hands PowerShell this text to run after it reads the person's profile.
# It wraps the prompt so the terminal learns where each prompt and command
# starts and ends (OSC 133) and which folder the shell is in (OSC 7).
# Without PSReadLine nothing says when a command starts, and one that runs would
# seem to wait at its prompt, where closing the terminal ends it: then nothing
# is done.
if ($function:PSConsoleHostReadLine -and (& {
    # PowerShell runs this text whatever its policy for script files. Restricted
    # is how Windows comes, so it stops nothing here unless a company set it.
    # AllSigned is always somebody's choice. Only Windows has such policies.
    if ($env:OS -ne 'Windows_NT') { return $true }
    # Get-ExecutionPolicy is taken from its assembly: by name, Windows
    # PowerShell may find PowerShell 7's, which it cannot load, and 7 asks
    # whether to trust the publisher where all scripts must be signed. It is
    # removed again so that the person's own use loads the module whole.
    $security = Import-Module -PassThru -Assembly (
        [System.Reflection.Assembly]::Load('Microsoft.PowerShell.Security'))
    $company = 'MachinePolicy', 'UserPolicy' | ForEach-Object { Get-ExecutionPolicy $_ }
    -not ((Get-ExecutionPolicy) -eq 'AllSigned' -or $company -contains 'Restricted')
    Remove-Module $security
})) {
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
        # The person's prompt may tell how the command ended, which it reads
        # from $?: that is the last thing done here, so fail as it did.
        if (-not $ok) { Write-Error 'failed' -ErrorAction Ignore }
        $text = & $global:__amuxPrompt
        $global:LASTEXITCODE = $code
        "$marks$text$esc]133;B$bel"
    }

    # The command line, as PSReadLine hands it over to be run. Its history
    # handler would not do: it is not asked about a line run twice running.
    $global:__amuxReadLine = $function:PSConsoleHostReadLine
    function global:PSConsoleHostReadLine {
        $line = & $global:__amuxReadLine
        if ("$line".Trim()) {
            [Console]::Write("$([char]27)]133;C;cmdline_url=$(__amuxEncode $line)$([char]7)")
        }
        $line
    }
}

# PowerShell puts this text in the session's history once it has run, so the
# first prompt takes it out, then leaves its place to the prompt there was.
$global:__amuxThen = $function:prompt
function global:prompt {
    Clear-History -Newest -Count 1
    $function:global:prompt = $global:__amuxThen
    Remove-Variable __amuxThen -Scope Global
    prompt
}
