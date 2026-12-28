# Has others do only what `sddl` says with process `pid`, if there is one. Then runs `program` with
# `arguments`, if there is one, without the debug privilege, with which an administrator may do
# everything anyway, and exits with its exit code. These are in GUARDED_JOB, as JSON. Also used by
# scripts/update-chain/windows.mjs.
$ErrorActionPreference = 'Stop'
$job = $env:GUARDED_JOB | ConvertFrom-Json
Add-Type -Namespace Guard -Name Native -MemberDefinition @'
[DllImport("kernel32", SetLastError = true)] public static extern IntPtr OpenProcess(int access, bool inherit, int id);
[DllImport("kernel32")] public static extern IntPtr GetCurrentProcess();
[DllImport("advapi32", SetLastError = true)] public static extern bool SetKernelObjectSecurity(IntPtr handle, int part, byte[] descriptor);
[DllImport("advapi32", SetLastError = true)] public static extern bool OpenProcessToken(IntPtr process, int access, out IntPtr token);
[DllImport("advapi32", SetLastError = true)] public static extern bool LookupPrivilegeValue(string system, string name, out long luid);
[StructLayout(LayoutKind.Sequential, Pack = 4)] public struct Privileges { public int Count; public long Luid; public int Attributes; }
[DllImport("advapi32", SetLastError = true)] public static extern bool AdjustTokenPrivileges(IntPtr token, bool all, ref Privileges to, int size, IntPtr before, IntPtr length);
'@
function Check($ok) { if (-not $ok) { throw [ComponentModel.Win32Exception]::new([Runtime.InteropServices.Marshal]::GetLastWin32Error()) } }

if ($job.pid) {
  $descriptor = [Security.AccessControl.RawSecurityDescriptor]::new($job.sddl)
  $bytes = [byte[]]::new($descriptor.BinaryLength)
  $descriptor.GetBinaryForm($bytes, 0)
  # WRITE_DAC, DACL_SECURITY_INFORMATION
  $process = [Guard.Native]::OpenProcess(0x40000, $false, $job.pid)
  Check ($process -ne [IntPtr]::Zero)
  Check ([Guard.Native]::SetKernelObjectSecurity($process, 4, $bytes))
}
if (-not $job.program) { exit 0 }

$token = [IntPtr]::Zero
# TOKEN_ADJUST_PRIVILEGES and TOKEN_QUERY
Check ([Guard.Native]::OpenProcessToken([Guard.Native]::GetCurrentProcess(), 0x28, [ref]$token))
$privileges = [Guard.Native+Privileges]::new()
$privileges.Count = 1
# SE_PRIVILEGE_REMOVED
$privileges.Attributes = 4
$luid = [long]0
Check ([Guard.Native]::LookupPrivilegeValue($null, 'SeDebugPrivilege', [ref]$luid))
$privileges.Luid = $luid
Check ([Guard.Native]::AdjustTokenPrivileges($token, $false, [ref]$privileges, 0, [IntPtr]::Zero, [IntPtr]::Zero))

$run = [Diagnostics.Process]::Start([Diagnostics.ProcessStartInfo]@{ FileName = $job.program; Arguments = $job.arguments; UseShellExecute = $false })
$run.WaitForExit()
exit $run.ExitCode
