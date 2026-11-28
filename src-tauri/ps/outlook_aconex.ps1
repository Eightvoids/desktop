# 1.5.2 Aconex fast scan (READ ONLY): one run over every chosen folder for the whole period. Outlook's table view hands over
# only subject, sender, date and id (no email is opened); only Aconex emails – a reference in the subject (also RE: / FW:),
# Aconex in the sender or subject, or "Aconex" in the text (Outlook's own search index) – are opened and handed over.
$ol = EvOutlook
$ns = $ol.GetNamespace('MAPI')
$root = $ns.DefaultStore.GetRootFolder()
$ic = [Globalization.CultureInfo]::InvariantCulture
$rk = [Globalization.DateTimeStyles]::RoundtripKind
$since = [datetime]::Parse($env:EV_SINCE, $ic, $rk).ToLocalTime()
$until = (Get-Date).AddDays(1)
if ($env:EV_UNTIL) { $until = [datetime]::Parse($env:EV_UNTIL, $ic, $rk).ToLocalTime() }
$want = @(([string]$env:EV_FOLDERS) -split "`n" | ForEach-Object { $_.Trim() } | Where-Object { $_ })
$known = @{}
if ($env:EV_KNOWN -and (Test-Path -LiteralPath $env:EV_KNOWN)) { foreach ($l in [IO.File]::ReadAllLines($env:EV_KNOWN)) { if ($l) { $known[$l.Trim()] = 1 } } }
$rx = [regex]'(?i)\b[A-Z][A-Z0-9&]{1,7}-[A-Z]{2,10}-\d{3,8}\b|aconex'
$pMid = 'http://schemas.microsoft.com/mapi/proptag/0x1035001F'
$cand = @{}
$scan = 0
function Take($e, $rt, $rel, $mid) {
  if (-not $e -or $cand.ContainsKey($e)) { return }
  if ($mid -and $known.ContainsKey($mid)) { return }
  $cand[$e] = [pscustomobject]@{ t = $rt; e = $e; fo = $rel }
}
function Scan($f) {
  $rel = EvRel $f
  $flt = "[ReceivedTime] >= '" + $since.AddMinutes(-1).ToString('g') + "' AND [ReceivedTime] < '" + $until.ToString('g') + "'"
  $t = $null
  try { $t = $f.GetTable($flt, 0) } catch { try { $t = $f.GetTable() } catch { return } }
  try { $t.Columns.RemoveAll(); foreach ($c in @('EntryID', 'Subject', 'SenderEmailAddress', 'ReceivedTime', 'MessageClass')) { [void]$t.Columns.Add($c) }; [void]$t.Columns.Add($pMid) } catch { }
  while (-not $t.EndOfTable) {
    $r = $t.GetNextRow()
    $script:scan++
    $mc = ''; try { $mc = [string]$r.Item('MessageClass') } catch { }
    if ($mc -notlike 'IPM.Note*') { continue }
    $rt = $null; try { $rt = [datetime]$r.Item('ReceivedTime') } catch { }
    if ($null -eq $rt -or $rt -lt $since -or $rt -ge $until) { continue }
    $s = ''; try { $s = [string]$r.Item('Subject') } catch { }
    $fe = ''; try { $fe = [string]$r.Item('SenderEmailAddress') } catch { }
    if (-not $rx.IsMatch($s + ' ' + $fe)) { continue }
    $mid = ''; try { $mid = [string]$r.Item($pMid) } catch { }
    Take ([string]$r.Item('EntryID')) $rt $rel $mid
  }
  # forwards with a new subject: "Aconex" anywhere in the text, found by Outlook's own search index
  try {
    $hits = $f.Items.Restrict("@SQL=""urn:schemas:httpmail:textdescription"" ci_phrasematch 'aconex'")
    foreach ($it in $hits) {
      $rt = $null; try { $rt = [datetime]$it.ReceivedTime } catch { }
      if ($null -eq $rt -or $rt -lt $since -or $rt -ge $until) { continue }
      $mid = ''; try { $mid = [string]$it.PropertyAccessor.GetProperty($pMid) } catch { }
      Take ([string]$it.EntryID) $rt $rel $mid
    }
  } catch { }
}
function Walk($f, $d) {
  foreach ($c in $f.Folders) {
    try { if ($c.DefaultItemType -ne 0) { continue } } catch { continue }
    if ($want.Count -eq 0 -or (EvWanted (EvRel $c) $want)) { Scan $c }
    if ($d -lt 8) { Walk $c ($d + 1) }
  }
}
Walk $root 1
$out = New-Object System.Collections.ArrayList
foreach ($x in ($cand.Values | Sort-Object t -Descending)) {
  $it = $null; try { $it = $ns.GetItemFromID($x.e) } catch { }
  if ($null -eq $it) { continue }
  $id = ''; try { $id = [string]$it.PropertyAccessor.GetProperty($pMid) } catch { }
  if (-not $id) { $id = 'entry:' + $it.EntryID }
  $fe = ''
  try { if ($it.SenderEmailType -eq 'EX') { $fe = $it.Sender.GetExchangeUser().PrimarySmtpAddress } else { $fe = $it.SenderEmailAddress } } catch { try { $fe = $it.SenderEmailAddress } catch { } }
  $body = ''; try { $body = [string]$it.Body; if ($body.Length -gt 100000) { $body = $body.Substring(0, 100000) } } catch { }
  $att = New-Object System.Collections.ArrayList
  try { foreach ($a in $it.Attachments) { if (EvAttOk $a) { [void]$att.Add(@{ n = [string]$a.FileName; size = [int64]$a.Size }) } } } catch { }
  [void]$out.Add(@{ id = $id; entry = [string]$it.EntryID; s = [string]$it.Subject; f = [string]$it.SenderName; fe = [string]$fe;
    to = [string]$it.To; cc = [string]$it.CC; d = $x.t.ToUniversalTime().ToString("yyyy-MM-dd'T'HH:mm:ss'Z'", $ic); fo = $x.fo; b = $body; att = @($att) })
}
ConvertTo-Json -InputObject @{ n = $scan; rows = @($out) } -Depth 5 -Compress
