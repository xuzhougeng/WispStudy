# Fixed script, paths passed as data. Disable macros before opening the temporary copy.
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$word = $env:WISP_CONVERT_KIND -eq 'Word'
$application = $null
$document = $null
try {
    if ($word) {
        $application = New-Object -ComObject Word.Application
        $application.Visible = $false
        $application.DisplayAlerts = 0
        $application.AutomationSecurity = 3
        $links = $application.Options.UpdateLinksAtOpen
        $application.Options.UpdateLinksAtOpen = $false
        $inputPath = $env:WISP_CONVERT_INPUT
        $no = $false
        $yes = $true
        $password = ' '
        $document = $application.Documents.Open([ref]$inputPath, [ref]$no, [ref]$yes, [ref]$no, [ref]$password, [ref]$password, [ref]$no)
        $document.ExportAsFixedFormat($env:WISP_CONVERT_OUTPUT, 17)
    } else {
        # PowerPoint can return the user's instance. Do not quit it or close any other presentation.
        $application = New-Object -ComObject PowerPoint.Application
        $security = $application.AutomationSecurity
        $application.AutomationSecurity = 3
        $document = $application.Presentations.Open($env:WISP_CONVERT_INPUT, -1, 0, 0)
        $document.SaveAs($env:WISP_CONVERT_OUTPUT, 32)
    }
} finally {
    if ($null -ne $application) {
        if ($word) {
            if ($null -ne $links) { $application.Options.UpdateLinksAtOpen = $links }
            $discard = 0
            try { if ($null -ne $document) { $document.Close([ref]$discard) } }
            finally { $application.Quit([ref]$discard) }
        } else {
            if ($null -ne $security) { $application.AutomationSecurity = $security }
            if ($null -ne $document) { $document.Close() }
        }
        [void][Runtime.InteropServices.Marshal]::ReleaseComObject($application)
    }
}
