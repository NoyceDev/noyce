using System;
using System.IO;
using System.Reflection;
using System.Windows.Forms;
using Microsoft.Win32;

public static class CheckInstallerOptions {
    static void MakeShortcut(string lnkPath, string target) {
        Type shellType = Type.GetTypeFromProgID("WScript.Shell");
        object shell = Activator.CreateInstance(shellType);
        object link = shellType.InvokeMember("CreateShortcut", System.Reflection.BindingFlags.InvokeMethod, null, shell, new object[] { lnkPath });
        link.GetType().InvokeMember("TargetPath", System.Reflection.BindingFlags.SetProperty, null, link, new object[] { target });
        link.GetType().InvokeMember("Save", System.Reflection.BindingFlags.InvokeMethod, null, link, null);
    }

    private static void Assert(bool value, string message) { if (!value) throw new Exception(message); }
    [STAThread]
    public static int Main(string[] args) {
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        Assembly setup = Assembly.LoadFile(Path.GetFullPath(args[0]));
        using (Form form = (Form)Activator.CreateInstance(setup.GetType("SetupForm"), new object[] { false })) {
            var timer = (Timer)form.GetType().GetField("timer", BindingFlags.Instance | BindingFlags.NonPublic).GetValue(form);
            Assert(!timer.Enabled, "Setup must wait for Install before modifying the computer");
            foreach (string name in new[] { "installPath", "desktopShortcut", "startMenuShortcut", "startAtLogin", "explorerMenu", "installButton" })
                Assert(form.Controls.Find(name, true).Length == 1, "Missing setup option: " + name);
            if (args.Length > 1) {
                form.Show();
                Application.DoEvents();
                using (var bitmap = new System.Drawing.Bitmap(form.Width, form.Height)) {
                    form.DrawToBitmap(bitmap, new System.Drawing.Rectangle(0, 0, form.Width, form.Height));
                    bitmap.Save(args[1]);
                }
                form.Hide();
            }
        }
        Type integration = setup.GetType("InstallerIntegration");
        Assert(integration != null, "Missing Explorer integration");
        MethodInfo validate = integration.GetMethod("ValidateInstallDirectory");
        Assert(validate != null, "Folder validation must recognize previous desktop installer layouts");
        string files = Path.Combine(Path.GetTempPath(), "gnomcode-installer-files-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(files);
        try {
            MethodInfo safePath=integration.GetMethod("DesktopPayloadPath");
            Assert(safePath != null,"Desktop archive paths must be validated");
            foreach(string entry in new[]{"../outside.exe",@"C:\outside.exe",@"..\outside.exe","file:stream"}) {
                bool unsafeRejected=false;
                try {safePath.Invoke(null,new object[]{files,entry});} catch(TargetInvocationException){unsafeRejected=true;}
                Assert(unsafeRejected,"Archive must reject unsafe path: "+entry);
            }
            validate.Invoke(null, new object[] { files });
            string residue = Path.Combine(files, "desktop", "resources", "bin");
            Directory.CreateDirectory(residue);
            File.WriteAllText(Path.Combine(residue, "spawnt.exe"), "stale build");
            validate.Invoke(null, new object[] { files });
            File.WriteAllText(Path.Combine(files, "unrelated.txt"), "keep");
            bool rejected = false;
            try { validate.Invoke(null, new object[] { files }); } catch (TargetInvocationException) { rejected = true; }
            Assert(rejected, "Unrelated nonempty folders must still be rejected");
            File.WriteAllText(Path.Combine(files, "gnomcode-desktop.exe"), "legacy launcher");
            File.WriteAllText(Path.Combine(files, "Update.exe"), "legacy updater");
            validate.Invoke(null, new object[] { files });
            File.Delete(Path.Combine(files, "gnomcode-desktop.exe"));
            File.Delete(Path.Combine(files, "Update.exe"));
            File.WriteAllText(Path.Combine(files, "gnomcode.exe"), "shipped payload");
            File.WriteAllText(Path.Combine(files, "open-console.vbs"), "legacy native launcher");
            validate.Invoke(null, new object[] { files });
            File.WriteAllText(Path.Combine(files, "user-notes.txt"), "keep");
            Directory.CreateDirectory(Path.Combine(files, "workspace"));
            File.WriteAllText(Path.Combine(files, "workspace", "code.txt"), "keep");
            MethodInfo remove = integration.GetMethod("RemovePayloadFiles");
            Assert(remove != null, "Uninstall needs non-recursive payload cleanup");
            remove.Invoke(null, new object[] { setup, files });
            Assert(!File.Exists(Path.Combine(files, "gnomcode.exe")), "Uninstall must remove shipped files");
            Assert(File.ReadAllText(Path.Combine(files, "user-notes.txt")) == "keep", "Uninstall must preserve unrelated files");
            Assert(File.Exists(Path.Combine(files, "workspace", "code.txt")), "Uninstall must preserve subdirectories");

            string emptyLeftover = Path.Combine(Path.GetTempPath(), "gnomcode-installer-empty-" + Guid.NewGuid().ToString("N"));
            try {
                Directory.CreateDirectory(Path.Combine(emptyLeftover, "desktop", "resources", "bin"));
                validate.Invoke(null, new object[] { emptyLeftover });
            } finally {
                if (Directory.Exists(emptyLeftover)) Directory.Delete(emptyLeftover, true);
            }
        } finally { Directory.Delete(files, true); }
        string testKey = @"Software\GnomcodeInstallerTests\" + Guid.NewGuid().ToString("N");
        try {
            using (RegistryKey root = Registry.CurrentUser.CreateSubKey(testKey)) {
                string dir = @"C:\Test folder & space\Gnomcode";
                var configure = integration.GetMethod("ConfigureExplorer");
                configure.Invoke(null, new object[] { root, dir, true });
                foreach (string verb in new[] { @"Software\Classes\Directory\shell\Gnomcode", @"Software\Classes\Directory\Background\shell\Gnomcode" }) {
                    using (RegistryKey key = root.OpenSubKey(verb + @"\command")) {
                        Assert(key != null, "Missing folder/background command");
                        string command = (string)key.GetValue("");
                        Assert(command.Contains("-File \"C:\\Test folder & space\\Gnomcode\\open-folder.ps1\""), "Launcher path must be quoted");
                        Assert(command.Contains(verb.Contains("Background") ? "\"%V\\.\"" : "\"%1\\.\""), "Explorer must pass the selected folder, including drive roots");
                    }
                }
                configure.Invoke(null, new object[] { root, dir, false });
                Assert(root.OpenSubKey(@"Software\Classes\Directory\shell\Gnomcode") == null, "Opt-out/uninstall must remove Explorer entry");

                var configureAutostart = integration.GetMethod("ConfigureAutostart");
                var isAutostart = integration.GetMethod("IsAutostartEnabled");
                Assert(configureAutostart != null && isAutostart != null, "Missing autostart helpers");
                string fakeInstall = Path.Combine(Path.GetTempPath(), "gnomcode-autostart-test-" + Guid.NewGuid().ToString("N"));
                Directory.CreateDirectory(Path.Combine(fakeInstall, "desktop"));
                try {
                    string fakeDesktop = Path.Combine(fakeInstall, "desktop", "gnomcode-desktop.exe");
                    File.WriteAllText(fakeDesktop, "stub");
                    using (RegistryKey approved = root.CreateSubKey(@"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run")) {
                        approved.SetValue("Gnomcode", new byte[] { 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0 }, RegistryValueKind.Binary);
                    }
                    configureAutostart.Invoke(null, new object[] { root, fakeInstall, true });
                    Assert((bool)isAutostart.Invoke(null, new object[] { root }), "Enabling autostart must clear StartupApproved disable state");
                    using (RegistryKey runKey = root.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Run")) {
                        string cmd = (string)runKey.GetValue("Gnomcode");
                        Assert(cmd == "\"" + fakeDesktop + "\" --background", "Autostart must launch desktop executable directly when present");
                    }
                    configureAutostart.Invoke(null, new object[] { root, fakeInstall, false });
                    Assert(!(bool)isAutostart.Invoke(null, new object[] { root }), "Disabling autostart must clear Run value");
                } finally {
                    Directory.Delete(fakeInstall, true);
                }

                // Legacy Squirrel detection and cleanup tests
                var findSquirrel = integration.GetMethod("FindSquirrelInstallDir");
                var uninstallSquirrel = integration.GetMethod("UninstallLegacySquirrel");
                Assert(findSquirrel != null && uninstallSquirrel != null, "Missing Squirrel cleanup helpers");
                string sqBase = Path.Combine(Path.GetTempPath(), "gnomcode-squirrel-test-" + Guid.NewGuid().ToString("N"));
                string sqLocal = Path.Combine(sqBase, "LocalAppData");
                string sqDir = Path.Combine(sqLocal, "gnomcode");
                string sqDesktop = Path.Combine(sqBase, "Desktop");
                string sqStartMenu = Path.Combine(sqBase, "StartMenu");
                string sqStartVendor = Path.Combine(sqStartMenu, "Vendor Co");
                string userDataDir = Path.Combine(sqBase, ".gnomcode");
                Directory.CreateDirectory(Path.Combine(sqDir, "app-1.3.0"));
                Directory.CreateDirectory(Path.Combine(sqDir, "packages"));
                Directory.CreateDirectory(sqDesktop);
                Directory.CreateDirectory(sqStartVendor);
                Directory.CreateDirectory(userDataDir);
                try {
                    File.WriteAllText(Path.Combine(sqDir, "Update.exe"), "stub");
                    File.WriteAllText(Path.Combine(sqDir, "gnomcode-desktop.exe"), "stub");
                    File.WriteAllText(Path.Combine(sqDir, "SquirrelSetup.log"), "log");
                    File.WriteAllText(Path.Combine(sqDir, "app-1.3.0", "gnomcode-desktop.exe"), "stub");
                    string otherExe = Path.Combine(sqBase, "other-app.exe");
                    File.WriteAllText(otherExe, "stub");
                    MakeShortcut(Path.Combine(sqDesktop, "Gnomcode.lnk"), Path.Combine(sqDir, "Update.exe"));
                    MakeShortcut(Path.Combine(sqStartVendor, "Gnomcode.lnk"), Path.Combine(sqDir, "Update.exe"));
                    MakeShortcut(Path.Combine(sqDesktop, "Gnomcode Notes.lnk"), otherExe);
                    using (RegistryKey otherKey = root.CreateSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\gnomcode-other-tool")) {
                        otherKey.SetValue("DisplayName", "Gnomcode Other Tool");
                        otherKey.SetValue("UninstallString", "\"" + otherExe + "\" /remove");
                    }
                    File.WriteAllText(Path.Combine(userDataDir, "state.db"), "keep-user-data");
                    using (RegistryKey sqKey = root.CreateSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\gnomcode")) {
                        sqKey.SetValue("DisplayName", "Gnomcode");
                        sqKey.SetValue("InstallLocation", sqDir);
                        sqKey.SetValue("UninstallString", "\"" + Path.Combine(sqDir, "Update.exe") + "\" --uninstall");
                    }
                    string detected = (string)findSquirrel.Invoke(null, new object[] { root, sqLocal });
                    Assert(string.Equals(detected, sqDir, StringComparison.OrdinalIgnoreCase), "Must detect legacy Squirrel install");
                    var leftovers = new System.Collections.Generic.List<string>();
                    bool removed = (bool)uninstallSquirrel.Invoke(null, new object[] { root, sqLocal, sqDesktop, sqStartMenu, leftovers });
                    Assert(removed, "Must report legacy Squirrel install removed");
                    Assert(!File.Exists(Path.Combine(sqDir, "Update.exe")), "Must remove Squirrel Update.exe");
                    Assert(!Directory.Exists(Path.Combine(sqDir, "app-1.3.0")), "Must remove Squirrel app-* folder");
                    Assert(!File.Exists(Path.Combine(sqDesktop, "Gnomcode.lnk")), "Must remove legacy desktop shortcut");
                    Assert(!File.Exists(Path.Combine(sqStartVendor, "Gnomcode.lnk")), "Must remove legacy Start menu shortcut");
                    Assert(!Directory.Exists(sqStartVendor), "Must prune empty legacy Start menu folder");
                    Assert(root.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\gnomcode") == null, "Must remove legacy Squirrel uninstall registry entry");
                    Assert(File.ReadAllText(Path.Combine(userDataDir, "state.db")) == "keep-user-data", "Must never touch user data in .gnomcode");
                    Assert(File.Exists(Path.Combine(sqDesktop, "Gnomcode Notes.lnk")), "Must keep shortcuts that do not point into the Squirrel install");
                    Assert(root.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\gnomcode-other-tool") != null, "Must keep unrelated Uninstall keys without Update.exe");
                    // The stub Update.exe cannot execute, which must itself be reported rather than swallowed.
                    Assert(leftovers.Exists(x => x.IndexOf("old uninstaller", StringComparison.OrdinalIgnoreCase) >= 0), "A failing Update.exe must be reported");
                    leftovers.RemoveAll(x => x.IndexOf("old uninstaller", StringComparison.OrdinalIgnoreCase) >= 0);
                    Assert(leftovers.Count == 0, "Clean removal must report no other leftovers: " + string.Join("; ", leftovers.ToArray()));

                    // Negative case: a locked file must be reported in plain English, not swallowed.
                    Directory.CreateDirectory(Path.Combine(sqDir, "app-1.3.0"));
                    File.WriteAllText(Path.Combine(sqDir, "Update.exe"), "stub");
                    using (FileStream locked = new FileStream(Path.Combine(sqDir, "SquirrelSetup.log"), FileMode.Create, FileAccess.ReadWrite, FileShare.None)) {
                        var lockedLeftovers = new System.Collections.Generic.List<string>();
                        uninstallSquirrel.Invoke(null, new object[] { root, sqLocal, sqDesktop, sqStartMenu, lockedLeftovers });
                        Assert(lockedLeftovers.Count > 0 && lockedLeftovers.Exists(x => x.IndexOf("SquirrelSetup.log", StringComparison.OrdinalIgnoreCase) >= 0), "Locked Squirrel file must be reported as a leftover");
                    }
                } finally {
                    Directory.Delete(sqBase, true);
                }
            }
        } finally { Registry.CurrentUser.DeleteSubKeyTree(testKey, false); }
        Console.WriteLine("PASS: setup waits for consent, exposes options, quotes/removes Explorer integration and preserves unrelated files on uninstall");
        return 0;
    }
}
