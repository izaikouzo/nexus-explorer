<#
.SYNOPSIS
  Nexus MCP server: lets an AI assistant (Claude Desktop, Claude Code and other MCP clients) read
  what Nexus shows and open folders or run commands in it, through Nexus's integration API
  (`nexus.exe --api`, docs/integration.md).

.DESCRIPTION
  A Model Context Protocol server over standard input and output (one JSON-RPC message a line).
  It only passes requests to the integration API, so the API's limits hold: nothing that changes
  files (delete, move, paste, new folder, undo, redo) can be run, and nothing goes over the
  network. Windows PowerShell 5.1 or PowerShell 7.

  Tools:
    nexus_state     the windows, tabs and panes, what each shows and what is selected
    nexus_open      shows a folder (or a file's folder with it selected) in Nexus
    nexus_commands  the commands nexus_run takes
    nexus_run       runs one of those commands in the active pane

.PARAMETER Exe
  Path of nexus.exe. Default: $env:NEXUS_EXE, then nexus.exe on PATH.

.PARAMETER Test
  Runs nexus_state and nexus_commands once, prints the replies and exits (to check the setup).

.EXAMPLE
  Claude Desktop (claude_desktop_config.json):
  {
    "mcpServers": {
      "nexus": {
        "command": "powershell.exe",
        "args": ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                 "E:\\nexus\\work\\nexus\\tools\\nexus-mcp\\nexus-mcp.ps1",
                 "-Exe", "E:\\nexus\\work\\nexus\\target\\release\\nexus.exe"]
      }
    }
  }
#>
param(
    [string]$Exe = $env:NEXUS_EXE,
    [switch]$Test
)

$ErrorActionPreference = 'Stop'
$utf8 = New-Object System.Text.UTF8Encoding($false)
[Console]::InputEncoding = $utf8
[Console]::OutputEncoding = $utf8

if (-not $Exe) {
    $found = Get-Command nexus.exe -ErrorAction SilentlyContinue
    if ($found) { $Exe = $found.Source }
}

# Sends one request to the integration API; returns the reply text (one line of JSON).
function Invoke-NexusApi([hashtable]$Request) {
    if (-not $Exe -or -not (Test-Path -LiteralPath $Exe)) {
        throw "nexus.exe not found: pass -Exe or set NEXUS_EXE"
    }
    $json = $Request | ConvertTo-Json -Compress -Depth 10
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Exe
    $psi.Arguments = '--api -'
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardInput = $true
    $psi.RedirectStandardOutput = $true
    $psi.StandardOutputEncoding = $utf8
    $p = [System.Diagnostics.Process]::Start($psi)
    $bytes = $utf8.GetBytes($json)
    $p.StandardInput.BaseStream.Write($bytes, 0, $bytes.Length)
    $p.StandardInput.Close()
    $reply = $p.StandardOutput.ReadToEnd()
    if (-not $p.WaitForExit(15000)) {
        try { $p.Kill() } catch {}
        throw "Nexus did not answer in time"
    }
    return $reply.Trim()
}

$tools = @(
    @{
        name        = 'nexus_state'
        description = 'What Nexus shows: its windows (front to back), their tabs and panes, the folder or page each pane shows, and (with selection) the selected items as full paths.'
        inputSchema = @{
            type       = 'object'
            properties = @{ selection = @{ type = 'boolean'; description = 'Include the selected items (default false).' } }
        }
    },
    @{
        name        = 'nexus_open'
        description = "Shows a folder in Nexus's active pane (or a new tab) and brings the window to the front. A file's path opens its folder with the file selected."
        inputSchema = @{
            type       = 'object'
            properties = @{
                path    = @{ type = 'string'; description = 'Full path: a folder, a drive (D:\), a share (\\server\share) or a file.' }
                new_tab = @{ type = 'boolean'; description = 'Open in a new tab (default false).' }
                select  = @{ type = 'array'; items = @{ type = 'string' }; description = 'Names of items in that folder to select.' }
            }
            required   = @('path')
        }
    },
    @{
        name        = 'nexus_commands'
        description = 'The command ids nexus_run takes, with their names in Nexus''s language. Commands that change files are not among them.'
        inputSchema = @{ type = 'object'; properties = @{} }
    },
    @{
        name        = 'nexus_run'
        description = "Runs a command (an id from nexus_commands) in Nexus's active pane, as the command palette would."
        inputSchema = @{
            type       = 'object'
            properties = @{ id = @{ type = 'string'; description = 'A command id from nexus_commands.' } }
            required   = @('id')
        }
    }
)

# Runs a tool; returns @{ text; isError }.
function Invoke-Tool([string]$Name, $Arguments) {
    $request = @{ v = 1 }
    switch ($Name) {
        'nexus_state' {
            $request.cmd = 'state'
            $request.selection = [bool]($Arguments -and $Arguments.selection)
        }
        'nexus_open' {
            if (-not $Arguments -or -not $Arguments.path) { return @{ text = 'path is required'; isError = $true } }
            $request.cmd = 'open'
            $request.path = [string]$Arguments.path
            if ($Arguments.new_tab) { $request.new_tab = $true }
            if ($Arguments.select) { $request.select = @($Arguments.select | ForEach-Object { [string]$_ }) }
        }
        'nexus_commands' { $request.cmd = 'commands' }
        'nexus_run' {
            if (-not $Arguments -or -not $Arguments.id) { return @{ text = 'id is required'; isError = $true } }
            $request.cmd = 'run'
            $request.id = [string]$Arguments.id
        }
        default { return @{ text = "unknown tool: $Name"; isError = $true } }
    }
    try {
        $reply = Invoke-NexusApi $request
        return @{ text = $reply; isError = ($reply -match '"error"\s*:') }
    } catch {
        return @{ text = $_.Exception.Message; isError = $true }
    }
}

function Send([hashtable]$Message) {
    [Console]::Out.WriteLine(($Message | ConvertTo-Json -Compress -Depth 20))
    [Console]::Out.Flush()
}

if ($Test) {
    foreach ($name in 'nexus_state', 'nexus_commands') {
        $r = Invoke-Tool $name $null
        Write-Output "$name -> $($r.text)"
    }
    exit 0
}

while ($null -ne ($line = [Console]::In.ReadLine())) {
    if (-not $line.Trim()) { continue }
    try { $msg = $line | ConvertFrom-Json } catch {
        Send @{ jsonrpc = '2.0'; id = $null; error = @{ code = -32700; message = 'parse error' } }
        continue
    }
    $hasId = $msg.PSObject.Properties.Name -contains 'id'
    switch ($msg.method) {
        'initialize' {
            $version = if ($msg.params -and $msg.params.protocolVersion) { $msg.params.protocolVersion } else { '2025-06-18' }
            Send @{ jsonrpc = '2.0'; id = $msg.id; result = @{
                    protocolVersion = $version
                    capabilities    = @{ tools = @{} }
                    serverInfo      = @{ name = 'nexus'; version = '0.1.0' }
                } }
        }
        'ping' { Send @{ jsonrpc = '2.0'; id = $msg.id; result = @{} } }
        'tools/list' { Send @{ jsonrpc = '2.0'; id = $msg.id; result = @{ tools = $tools } } }
        'tools/call' {
            $r = Invoke-Tool $msg.params.name $msg.params.arguments
            Send @{ jsonrpc = '2.0'; id = $msg.id; result = @{
                    content = @(@{ type = 'text'; text = $r.text })
                    isError = $r.isError
                } }
        }
        default {
            # Notifications (no id) need no answer.
            if ($hasId) {
                Send @{ jsonrpc = '2.0'; id = $msg.id; error = @{ code = -32601; message = "method not found: $($msg.method)" } }
            }
        }
    }
}
