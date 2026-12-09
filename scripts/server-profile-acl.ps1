# Shared by the packaged PowerShell installer and embedded in the standalone native server.
function Restore-ServerProfileAccess([string]$Data, [string]$SavedSddl) {
  $acl = Get-Acl -LiteralPath $Data
  $acl.SetSecurityDescriptorSddlForm($SavedSddl, [Security.AccessControl.AccessControlSections]::Access)
  Set-Acl -LiteralPath $Data -AclObject $acl
  Remove-Item -LiteralPath (Join-Path $Data 'server-service-acl.sddl')
}

function Grant-ServerProfileAccess([string]$Data, [string]$Application) {
  if (Test-Path -LiteralPath (Join-Path $Data 'server.lock')) {
    throw 'Stop the server before changing profile access.'
  }
  $directory = Get-Item -LiteralPath $Data -Force
  $app = Get-Item -LiteralPath $Application -Force
  if (-not $directory.PSIsContainer -or -not $directory.Parent -or
      $app.FullName.Equals($directory.FullName, [StringComparison]::OrdinalIgnoreCase) -or
      $app.FullName.StartsWith($directory.FullName.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Profile access requires a dedicated data directory outside the application and its parents.'
  }
  for ($item = $directory; $item; $item = $item.Parent) {
    if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
      throw 'Profile access cannot change a linked data directory.'
    }
  }
  $contents = @(Get-ChildItem -LiteralPath $Data -Force)
  if ($contents.Count -ne 1 -or $contents[0].Name -ne 'server.json' -or $contents[0].PSIsContainer -or
      ($contents[0].Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'Profile access requires a freshly initialized, stopped directory containing only server.json.'
  }
  $profileAcl = Get-Acl -LiteralPath $contents[0].FullName
  if ($profileAcl.AreAccessRulesProtected -or @($profileAcl.Access | Where-Object { -not $_.IsInherited }).Count) {
    throw 'server.json must inherit its permissions from the profile directory.'
  }

  $acl = Get-Acl -LiteralPath $Data
  $saved = $acl.Sddl
  $acl.SetAccessRuleProtection($true, $false)
  foreach ($rule in @($acl.Access)) { $acl.RemoveAccessRuleSpecific($rule) }
  $user = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
  foreach ($sid in @('S-1-5-18', 'S-1-5-32-544', $user, 'S-1-5-19') | Select-Object -Unique) {
    $rights = if ($sid -eq 'S-1-5-19') { 'Modify' } else { 'FullControl' }
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
      [Security.Principal.SecurityIdentifier]::new($sid), $rights, 'ContainerInherit,ObjectInherit', 'None', 'Allow'))
  }
  $saved | Out-File -LiteralPath (Join-Path $Data 'server-service-acl.sddl') -NoClobber -Encoding ASCII
  try {
    Set-Acl -LiteralPath $Data -AclObject $acl
  } catch {
    Restore-ServerProfileAccess $Data $saved
    throw
  }
  return $saved
}
