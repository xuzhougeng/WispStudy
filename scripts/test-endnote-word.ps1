# Windows acceptance test. Run only on a trusted fixture. Requires Word and EndNote CWYW.
# The .enl may be closed or already converted and open. Run again for the other state.
param(
    [Parameter(Mandatory)][string]$Document,
    [Parameter(Mandatory)][int]$References,
    [Parameter(Mandatory)][int]$Groups,
    [int]$Comments = -1,
    [int]$TimeoutSeconds = 90
)
$ErrorActionPreference = 'Stop'
# Word's Fields collection includes deleted citations on some builds. Count live and deleted
# instructions separately in the actual saved package, independent of WispStudy's parser.
function Get-CitationCounts([string]$Path) {
    $archive = [System.IO.Compression.ZipFile]::OpenRead($Path)
    try {
        $xml = New-Object System.Xml.XmlDocument
        $xml.XmlResolver = $null
        $stream = $archive.GetEntry('word/document.xml').Open()
        try { $xml.Load($stream) } finally { $stream.Dispose() }
        $ns = New-Object System.Xml.XmlNamespaceManager($xml.NameTable)
        $ns.AddNamespace('w', $xml.DocumentElement.NamespaceURI)
        $live = 0
        $deleted = 0
        foreach ($node in $xml.SelectNodes('//w:instrText | //w:delInstrText', $ns)) {
            if ($node.InnerText.Trim() -notmatch '^ADDIN EN\.CITE(?:\s|$)') { continue }
            if ($node.SelectSingleNode('ancestor::w:del | ancestor::w:moveFrom', $ns)) { $deleted++ }
            else { $live++ }
        }
        return @{ Live = $live; Deleted = $deleted }
    } finally { $archive.Dispose() }
}
$source = (Resolve-Path -LiteralPath $Document).Path
if ([IO.Path]::GetExtension($source) -ne '.docx') { throw 'Expected a DOCX fixture' }
$original = Get-CitationCounts $source
if ($original.Live -ne $Groups) { throw 'Unexpected initial group count' }
$folder = Join-Path (Split-Path -Parent $source) ("word-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $folder | Out-Null
Write-Output "Working copies in $folder"
$word = New-Object -ComObject Word.Application
$doc = $null
$own = $false
try {
    if ($word.Documents.Count) { throw 'Expected an empty, separate Word instance' }
    $own = $true
    $word.Visible = $false
    $word.DisplayAlerts = 0
    $addin = $word.COMAddIns.Item('EndNote.WordAddin.Connect')
    if (!$addin.Connect) { throw 'EndNote CWYW is not connected' }
    Write-Output "Word $($word.Version), CWYW connected"
    foreach ($round in 1..2) {
        $path = Join-Path $folder "round-$round.docx"
        Copy-Item -LiteralPath $source -Destination $path
        $doc = $word.Documents.Open($path, $false, $false, $false)
        if ($word.ActiveDocument.FullName -ne $path) { throw 'Unexpected active document' }
        $track = $doc.TrackRevisions
        $before = $doc.Content.Text
        $word.Run('Project.EndNoteMacros.ENFormatBibliography')
        $timer = [Diagnostics.Stopwatch]::StartNew()
        $stable = 0
        $last = ''
        do {
            Start-Sleep -Milliseconds 1000
            if ($word.ActiveDocument.FullName -ne $path) { throw 'Document changed while formatting' }
            $text = $doc.Content.Text
            if ($text -ceq $last -and $doc.TrackRevisions -eq $track) { $stable++ } else { $stable = 0 }
            $last = $text
            if ($timer.Elapsed.TotalSeconds -gt $TimeoutSeconds) { throw 'Formatting did not settle' }
        } until ($timer.Elapsed.TotalSeconds -ge 15 -and $stable -ge 4)
        $doc.Save()
        $doc.Close(0)
        $saved = Get-CitationCounts $path
        $doc = $word.Documents.Open($path, $false, $true, $false)
        $invalid = [regex]::Matches($doc.Content.Text, '(?i)INVALID CITATION').Count
        $groupsFound = 0
        $bibliographies = 0
        $count = 0
        foreach ($field in $doc.Fields) {
            $code = $field.Code.Text.Trim()
            if ($code -match '^ADDIN EN\.CITE(?:\s|\x13|$)') { $groupsFound++ }
            if ($code -match '^ADDIN EN\.REFLIST') {
                $bibliographies++
                $count = @($field.Result.Text -split '\r' | Where-Object { $_.Trim() }).Count
            }
        }
        Write-Output "Round $round live=$($saved.Live) deleted=$($saved.Deleted) WordFields=$groupsFound references=$count invalid=$invalid comments=$($doc.Comments.Count) revisions=$($doc.Revisions.Count) track=$($doc.TrackRevisions) textChanged=$($before -cne $doc.Content.Text)"
        if ($invalid -or $bibliographies -ne 1 -or $count -ne $References -or $saved.Live -ne $Groups -or $saved.Deleted -ne $original.Deleted) { throw 'Check citations and bibliography' }
        if ($Comments -ge 0 -and $doc.Comments.Count -ne $Comments) { throw 'Comment count changed' }
        if ($track -ne $doc.TrackRevisions) { throw 'Tracking mode changed' }
        $doc.Close(0)
        $doc = $null
        $source = $path
    }
} finally {
    if ($null -ne $doc) { $doc.Close(0) }
    if ($own -and !$word.Documents.Count) { $word.Quit(0) }
}
