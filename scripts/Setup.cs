using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Win32;

[assembly: AssemblyTitle("Noyce Setup")]
[assembly: AssemblyProduct("Noyce")]
[assembly: AssemblyDescription("Noyce, the open-source Agentic Development Environment")]
[assembly: AssemblyCompany("Noyce")]
[assembly: AssemblyVersion("2.0.0.0")]
[assembly: AssemblyFileVersion("2.0.0.0")]

public static class DeviceTheme
{
    public static void Apply(Control root) {
        bool light = false;
        using (RegistryKey key = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")) { light = key != null && Convert.ToInt32(key.GetValue("AppsUseLightTheme", 0)) == 1; }
        if (!light) return;
        root.BackColor = Color.FromArgb(246, 247, 248);
        root.ForeColor = Color.FromArgb(12, 17, 25);
        foreach (Control child in root.Controls) {
            if (child is Label) child.ForeColor = child.ForeColor.R > 240 && child.ForeColor.G < 120 ? Color.FromArgb(212, 16, 46) : Color.FromArgb(74, 85, 101);
        }
    }
}

public class BrandProgressBar : Control
{
    private int value;
    public ProgressBarStyle Style { get; set; }
    public int Value { get { return value; } set { this.value = Math.Max(0, Math.Min(100, value)); Invalidate(); } }
    public BrandProgressBar() { DoubleBuffered = true; AccessibleName = "Installation progress"; }
    protected override void OnPaint(PaintEventArgs e) {
        using (Brush track = new SolidBrush(Color.FromArgb(36, 36, 40))) e.Graphics.FillRectangle(track, ClientRectangle);
        using (Brush fill = new SolidBrush(Color.FromArgb(79, 103, 240))) e.Graphics.FillRectangle(fill, 0, 0, Width * value / 100, Height);
    }
}

public class SetupForm : Form
{
    private Label lblTitle;
    private Label lblStatus;
    private BrandProgressBar progressBar;
    private System.Windows.Forms.Timer timer;
    private int step = 0;
    private string installDir;
    private string exeDest;
    private TextBox installPath;
    private CheckBox desktopShortcut, startMenuShortcut, startAtLogin, explorerMenu;
    private Button installButton, browseButton, cancelButton;

    [DllImport("user32.dll")]
    public static extern int SendMessage(IntPtr hWnd, int Msg, int wParam, int lParam);
    [DllImport("user32.dll")]
    public static extern bool ReleaseCapture();

    public SetupForm(bool preview = false)
    {
        this.FormBorderStyle = FormBorderStyle.FixedDialog;
        this.MaximizeBox = false;
        this.MinimizeBox = false;
        this.AutoScaleMode = AutoScaleMode.Dpi;
        this.StartPosition = FormStartPosition.CenterScreen;
        this.ClientSize = new Size(560, 470);
        this.BackColor = Color.FromArgb(7, 7, 8); // #070708
        this.ForeColor = Color.FromArgb(246, 247, 248); // #f6f7f8
        this.DoubleBuffered = true;
        this.Text = "Noyce Setup";
        this.Font = new Font("Segoe UI", 9);
        using (Stream icon = Assembly.GetExecutingAssembly().GetManifestResourceStream("noyce.ico")) {
            if (icon != null) using (var embedded = new Icon(icon)) this.Icon = (Icon)embedded.Clone();
        }

        // Install folder, registry keys and the autostart and Explorer entries keep their Gnomcode-era names,
        // so upgrading from Gnomcode replaces the existing installation in place instead of adding a second one.
        installDir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Gnomcode");
        using (RegistryKey key = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\Gnomcode")) {
            if (key != null) installDir = key.GetValue("InstallLocation", installDir).ToString();
        }
        exeDest = Path.Combine(installDir, "noyce.exe");

        // Draggable form
        this.MouseDown += (s, e) => {
            if (e.Button == MouseButtons.Left) {
                ReleaseCapture();
                SendMessage(Handle, 0xA1, 0x2, 0);
            }
        };

        // Title
        lblTitle = new Label();
        lblTitle.Text = "Noyce";
        lblTitle.Font = new Font("Segoe UI", 15, FontStyle.Bold);
        lblTitle.ForeColor = Color.White;
        lblTitle.Location = new Point(88, 38);
        lblTitle.AutoSize = true;
        this.Controls.Add(lblTitle);

        Label lblSub = new Label();
        lblSub.Text = "Your agents. One view.";
        lblSub.Font = new Font("Segoe UI", 9.5f, FontStyle.Regular);
        lblSub.ForeColor = Color.FromArgb(169, 180, 194); // #a9b4c2
        lblSub.Location = new Point(90, 72);
        lblSub.AutoSize = true;
        this.Controls.Add(lblSub);

        // Status
        lblStatus = new Label();
        lblStatus.Text = "Choose where to install Noyce for your Windows account.";
        lblStatus.Font = new Font("Segoe UI", 9.0f, FontStyle.Regular);
        lblStatus.ForeColor = Color.FromArgb(169, 180, 194);
        lblStatus.Location = new Point(36, 105);
        lblStatus.Size = new Size(490, 36);
        this.Controls.Add(lblStatus);

        // Progress Bar
        progressBar = new BrandProgressBar();
        progressBar.Location = new Point(36, 372);
        progressBar.Size = new Size(488, 10);
        progressBar.Style = ProgressBarStyle.Continuous;
        progressBar.Value = 0;
        this.Controls.Add(progressBar);

        // Version badge
        Label lblVer = new Label();
        lblVer.Text = "v2.0.0  ·  64-bit Native";
        lblVer.Font = new Font("Segoe UI", 8.0f, FontStyle.Regular);
        lblVer.ForeColor = Color.FromArgb(141, 153, 170);
        lblVer.Location = new Point(36, 431);
        lblVer.AutoSize = true;
        this.Controls.Add(lblVer);

        Label pathLabel = new Label { Text = "Install location", Location = new Point(36, 146), AutoSize = true };
        Controls.Add(pathLabel);
        installPath = new TextBox { Name = "installPath", Text = installDir, Location = new Point(36, 170), Size = new Size(382, 26), BackColor = SystemColors.Window, ForeColor = SystemColors.WindowText };
        Controls.Add(installPath);
        browseButton = new Button { Text = "Browse...", Location = new Point(428, 168), Size = new Size(96, 30) };
        browseButton.Click += (s, e) => { using (var dialog = new FolderBrowserDialog { Description = "Choose a dedicated Noyce installation folder", SelectedPath = installPath.Text }) { if (dialog.ShowDialog(this) == DialogResult.OK) installPath.Text = dialog.SelectedPath; } };
        Controls.Add(browseButton);
        desktopShortcut = AddOption("desktopShortcut", "Create a desktop shortcut", 216, true);
        startMenuShortcut = AddOption("startMenuShortcut", "Add to the Start menu", 248, true);
        startAtLogin = AddOption("startAtLogin", "Start Noyce when I sign in to Windows", 280, InstallerIntegration.IsAutostartEnabled(Registry.CurrentUser));
        explorerMenu = AddOption("explorerMenu", "Add Open with Noyce to Explorer folders", 312, true);
        Controls.Add(new Label { Text = "Windows 11: available under Show more options.", Location = new Point(58, 341), AutoSize = true });
        installButton = new Button { Name = "installButton", Text = "Install", Location = new Point(324, 398), Size = new Size(96, 32) };
        installButton.Click += (s, e) => BeginInstall();
        Controls.Add(installButton);
        cancelButton = new Button { Text = "Cancel", Location = new Point(428, 398), Size = new Size(96, 32) };
        cancelButton.Click += (s, e) => Close();
        Controls.Add(cancelButton);
        foreach (Button button in new[] { browseButton, installButton, cancelButton }) { button.ForeColor = SystemColors.ControlText; button.BackColor = SystemColors.Control; button.UseVisualStyleBackColor = true; }
        AcceptButton = installButton;
        CancelButton = cancelButton;

        timer = new System.Windows.Forms.Timer();
        timer.Interval = 120;
        timer.Tick += OnTick;
        DeviceTheme.Apply(this);
        if (preview) lblStatus.Text = "Choose installation options. Preview does not install.";
        if (preview) installButton.Enabled = false;
    }

    private CheckBox AddOption(string name, string text, int top, bool selected) {
        var option = new CheckBox { Name = name, Text = text, Location = new Point(36, top), Size = new Size(488, 28), Checked = selected };
        Controls.Add(option);
        return option;
    }

    private void BeginInstall() {
        try {
            installDir = Path.GetFullPath(installPath.Text.Trim());
            InstallerIntegration.ValidateInstallDirectory(installDir);
            exeDest = Path.Combine(installDir, "noyce.exe");
            foreach (Control control in new Control[] { installPath, browseButton, desktopShortcut, startMenuShortcut, startAtLogin, explorerMenu, installButton, cancelButton }) control.Enabled = false;
            ControlBox = false;
            timer.Start();
        } catch (Exception ex) { MessageBox.Show(this, ex.Message, "Choose install location", MessageBoxButtons.OK, MessageBoxIcon.Warning); }
    }

    protected override void OnPaint(PaintEventArgs e)
    {
        base.OnPaint(e);
        Graphics g = e.Graphics;
        g.SmoothingMode = SmoothingMode.AntiAlias;

        // Draw border
        using (Pen p = new Pen(Color.FromArgb(36, 36, 40), 1.5f)) {
            g.DrawRectangle(p, 0, 0, this.Width - 1, this.Height - 1);
        }

        // Draw the solid triangle-and-square Noyce mark.
        using (Stream mark = Assembly.GetExecutingAssembly().GetManifestResourceStream("noyce-mark.png")) {
            if (mark != null) using (Image image = Image.FromStream(mark)) g.DrawImage(image, 36, 34, 42, 42);
        }
    }

    private readonly List<string> legacyLeftovers = new List<string>();

    private void OnTick(object sender, EventArgs e)
    {
        try {
            step++;
            if (step == 2) {
                lblStatus.Text = "Removing previous installation and stopping background processes...";
                progressBar.Value = 20;
                string localAppData = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
                string desktopDir = Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory);
                string startMenuPrograms = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), @"Microsoft\Windows\Start Menu\Programs");
                lblStatus.Refresh();
                InstallerIntegration.StopNoyceProcesses(installDir, InstallerIntegration.FindSquirrelInstallDir(Registry.CurrentUser, localAppData));
                InstallerIntegration.UninstallLegacySquirrel(Registry.CurrentUser, localAppData, desktopDir, startMenuPrograms, legacyLeftovers);
                Directory.CreateDirectory(installDir);
            } else if (step == 4) {
                lblStatus.Text = "Installing Noyce engine...";
                progressBar.Value = 45;
                ExtractEmbeddedFiles();
            } else if (step == 6) {
                lblStatus.Text = "Registering Windows Add or Remove Programs...";
                progressBar.Value = 65;
                RegisterUninstallEntry();
            } else if (step == 8) {
                lblStatus.Text = "Creating desktop and Start menu shortcuts...";
                progressBar.Value = 80;
                CreateShortcuts();
            } else if (step == 10) {
                lblStatus.Text = "Registering autostart and system tray...";
                progressBar.Value = 92;
                ConfigureAutostart();
                InstallerIntegration.ConfigureExplorer(Registry.CurrentUser, installDir, explorerMenu.Checked);
            } else if (step == 12) {
                lblStatus.Text = "Launching Noyce...";
                progressBar.Value = 100;
            } else if (step == 14) {
                timer.Stop();
                if (legacyLeftovers.Count > 0 && Environment.GetEnvironmentVariable("NOYCE_SETUP_NO_LAUNCH") != "1") {
                    MessageBox.Show(this, "Noyce is installed, but the older version could not be fully removed.\n\nWhat is left: " +
                        string.Join("; ", legacyLeftovers.ToArray()) +
                        "\n\nWhy: those files or entries were locked or protected.\n\nHow to recover: close any open Noyce windows, then remove the older entry from Settings > Apps > Installed apps, or restart Windows and run Setup again.",
                        "Noyce Setup", MessageBoxButtons.OK, MessageBoxIcon.Warning);
                }
                if (Environment.GetEnvironmentVariable("NOYCE_SETUP_NO_LAUNCH") != "1") LaunchNoyce();
                this.Close();
            }
        } catch (Exception ex) {
            timer.Stop();
            Environment.ExitCode = 1;
            lblStatus.Text = "Installation failed. Close setup and try again.";
            ControlBox = true;
            cancelButton.Enabled = true;
            string recovery = "Noyce could not finish installing.\n\nReason: " + ex.Message +
                "\n\nHow to recover: Close any open Noyce windows or terminal sessions, wait a few seconds, and run Noyce Setup again. If files are still locked, restart Windows and re-run setup.";
            MessageBox.Show(this, recovery, "Noyce Setup", MessageBoxButtons.OK, MessageBoxIcon.Error);
        }
    }

    private void ExtractEmbeddedFiles()
    {
        // Processes were already stopped in step 2, before the legacy cleanup.
        Assembly asm = Assembly.GetExecutingAssembly();
        foreach (string resName in asm.GetManifestResourceNames()) {
            if (resName == "desktop.zip") {
                using(Stream desktop=asm.GetManifestResourceStream(resName)) InstallerIntegration.ExtractDesktop(desktop,installDir);
                continue;
            }
            string fileName = resName;
            if (resName.StartsWith("payload.")) {
                fileName = resName.Substring("payload.".Length);
            }
            string dest = Path.Combine(installDir, fileName);
            using (Stream s = asm.GetManifestResourceStream(resName))
            using (FileStream fs = new FileStream(dest, FileMode.Create, FileAccess.Write)) {
                s.CopyTo(fs);
            }
        }

        // Copy setup binary itself as Noyce-Uninstall.exe
        string currentExe = Process.GetCurrentProcess().MainModule.FileName;
        string uninstallerDest = Path.Combine(installDir, "Noyce-Uninstall.exe");
        File.Copy(currentExe, uninstallerDest, true);
        try { File.Delete(Path.Combine(installDir, "Gnomcode-Uninstall.exe")); } catch {}
    }

    private void RegisterUninstallEntry()
    {

        using(RegistryKey appId=Registry.CurrentUser.CreateSubKey(@"Software\Classes\AppUserModelId\app.gnomcode.desktop")) {
            appId.SetValue("DisplayName","Noyce");
            appId.SetValue("IconUri",Path.Combine(installDir,"noyce.ico"));
        }
        using (RegistryKey key = Registry.CurrentUser.CreateSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\Gnomcode")) {
            if (key != null) {
                string uninstallExe = Path.Combine(installDir, "Noyce-Uninstall.exe");
                string ico = Path.Combine(installDir, "noyce.ico");
                key.SetValue("DisplayName", "Noyce");
                key.SetValue("DisplayVersion", "2.0.0");
                key.SetValue("Publisher", "Noyce");
                key.SetValue("DisplayIcon", ico + ",0");
                key.SetValue("InstallLocation", installDir);
                key.SetValue("UninstallString", "\"" + uninstallExe + "\" --uninstall");
                key.SetValue("QuietUninstallString", "\"" + uninstallExe + "\" --uninstall --quiet");
                key.SetValue("EstimatedSize", 16500, RegistryValueKind.DWord);
                key.SetValue("NoModify", 1, RegistryValueKind.DWord);
                key.SetValue("NoRepair", 1, RegistryValueKind.DWord);
                key.SetValue("URLInfoAbout", "https://noyce.dev");
                key.SetValue("HelpLink", "https://noyce.dev/docs");
            }
        }
    }

    private void CreateShortcuts()
    {
        Type shellType = Type.GetTypeFromProgID("WScript.Shell");
        dynamic shell = Activator.CreateInstance(shellType);
        string vbs = Path.Combine(installDir, "open-console.vbs");
        string ico = Path.Combine(installDir, "noyce.ico");

        // Replace legacy shortcuts without changing the installation or data directory.
        foreach (string folder in new string[] { Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), @"Microsoft\Windows\Start Menu\Programs") }) {
            foreach (string name in new string[] { "Gnomcode.lnk", "Gnomcode Console.lnk" }) { string old = Path.Combine(folder, name); if (File.Exists(old)) File.Delete(old); }
        }

        // Desktop shortcut
        string desktopDir = Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory);
        string desktopLnk = Path.Combine(desktopDir, "Noyce.lnk");
        if (desktopShortcut.Checked) {
            dynamic scDesktop = shell.CreateShortcut(desktopLnk);
            scDesktop.TargetPath = Path.Combine(installDir,"desktop","noyce-desktop.exe");
            scDesktop.Arguments = "";
            scDesktop.IconLocation = ico + ",0";
            scDesktop.Description = "Noyce, the open-source Agentic Development Environment";
            scDesktop.WorkingDirectory = installDir;
            scDesktop.Save();
        }

        // Start Menu shortcut
        string startMenuDir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), @"Microsoft\Windows\Start Menu\Programs");
        string startLnk = Path.Combine(startMenuDir, "Noyce.lnk");
        if (startMenuShortcut.Checked) {
            dynamic scStart = shell.CreateShortcut(startLnk);
            scStart.TargetPath = Path.Combine(installDir,"desktop","noyce-desktop.exe");
            scStart.Arguments = "";
            scStart.IconLocation = ico + ",0";
            scStart.Description = "Noyce, the open-source Agentic Development Environment";
            scStart.WorkingDirectory = installDir;
            scStart.Save();
        }

        // Add to User PATH
        string curPath = Environment.GetEnvironmentVariable("Path", EnvironmentVariableTarget.User) ?? "";
        if (!Array.Exists(curPath.Split(';'), part => String.Equals(part.Trim(), installDir, StringComparison.OrdinalIgnoreCase))) {
            Environment.SetEnvironmentVariable("Path", curPath + ";" + installDir, EnvironmentVariableTarget.User);
        }
    }

    private void ConfigureAutostart()
    {
        InstallerIntegration.ConfigureAutostart(Registry.CurrentUser, installDir, startAtLogin.Checked);
    }

    private void LaunchNoyce()
    {
        try {
            string runTray = Path.Combine(installDir, "run-tray.vbs");
            string openConsole = Path.Combine(installDir, "open-console.vbs");

            string desktop=Path.Combine(installDir,"desktop","noyce-desktop.exe");
            if(File.Exists(desktop)) {
                Process.Start(new ProcessStartInfo {FileName=desktop,UseShellExecute=false,CreateNoWindow=true});
                return;
            }
            if (File.Exists(runTray)) {
                System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo {
                    FileName = "wscript.exe",
                    Arguments = "\"" + runTray + "\"",
                    UseShellExecute = false,
                    CreateNoWindow = true
                });
            }

            if (File.Exists(openConsole)) {
                System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo {
                    FileName = "wscript.exe",
                    Arguments = "\"" + openConsole + "\"",
                    UseShellExecute = false,
                    CreateNoWindow = true
                });
            }
        } catch {}
    }
}

public static class InstallerIntegration
{
    public static string DesktopPayloadPath(string installDir,string entry) {
        if(String.IsNullOrEmpty(entry) || Path.IsPathRooted(entry) || entry.IndexOf(':') >= 0) throw new IOException("Invalid desktop payload path");
        string root=Path.GetFullPath(Path.Combine(installDir,"desktop"))+Path.DirectorySeparatorChar;
        string dest=Path.GetFullPath(Path.Combine(root,entry));
        if(!dest.StartsWith(root,StringComparison.OrdinalIgnoreCase)) throw new IOException("Desktop payload escapes install folder");
        if(File.Exists(dest) && (File.GetAttributes(dest)&FileAttributes.ReparsePoint)!=0) throw new IOException("Desktop payload cannot replace linked files");
        for(string dir=Path.GetDirectoryName(dest);dir!=null && dir.Length>=root.Length-1;dir=Path.GetDirectoryName(dir)) {
            if(Directory.Exists(dir) && (File.GetAttributes(dir)&FileAttributes.ReparsePoint)!=0) throw new IOException("Desktop payload cannot use linked directories");
        }
        return dest;
    }

    public static void ExtractDesktop(Stream stream,string installDir) {
        using(var archive=new ZipArchive(stream,ZipArchiveMode.Read)) {
            foreach(var entry in archive.Entries) {
                if(entry.Name.Length==0)continue;
                string dest=DesktopPayloadPath(installDir,entry.FullName);
                Directory.CreateDirectory(Path.GetDirectoryName(dest));
                using(Stream source=entry.Open()) using(Stream output=File.Create(dest)) source.CopyTo(output);
            }
        }
    }

    public static void ValidateInstallDirectory(string installDir) {
        if (installDir.StartsWith(@"\\") || installDir == Path.GetPathRoot(installDir)) throw new IOException("Choose a dedicated folder on a local drive.");
        if (!Directory.Exists(installDir) || Directory.GetFiles(installDir, "*", SearchOption.AllDirectories).Length == 0) return;
        bool native = (File.Exists(Path.Combine(installDir, "noyce.exe")) || File.Exists(Path.Combine(installDir, "gnomcode.exe"))) &&
            (File.Exists(Path.Combine(installDir, "Noyce-Uninstall.exe")) || File.Exists(Path.Combine(installDir, "Gnomcode-Uninstall.exe")) || File.Exists(Path.Combine(installDir, "open-console.vbs")));
        bool desktop = File.Exists(Path.Combine(installDir, "gnomcode-desktop.exe")) && File.Exists(Path.Combine(installDir, "Update.exe"));
        // An uninstall keeps files it did not write, which can leave only stale files under desktop\ (the folder
        // this installer owns and replaces). Treat that residue as a previous installation instead of blocking the default path.
        string owned = Path.Combine(installDir, "desktop") + Path.DirectorySeparatorChar;
        bool residue = Array.TrueForAll(Directory.GetFiles(installDir, "*", SearchOption.AllDirectories),
            f => f.StartsWith(owned, StringComparison.OrdinalIgnoreCase));
        if (!native && !desktop && !residue) throw new IOException("Choose an empty folder or an existing Noyce installation.");
    }

    private static void PruneEmptyAncestors(string startDir, string stopDir) {
        string root = Path.GetFullPath(stopDir).TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar);
        string dir = Path.GetFullPath(startDir).TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar);
        while (dir.Length > root.Length && dir.StartsWith(root + Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase)) {
            if (!Directory.Exists(dir) || Directory.GetFileSystemEntries(dir).Length > 0) break;
            Directory.Delete(dir, false);
            dir = Path.GetDirectoryName(dir);
            if (string.IsNullOrEmpty(dir)) break;
        }
    }

    public static void RemovePayloadFiles(Assembly payload, string installDir) {
        var parentDirs = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        using(Stream stream=payload.GetManifestResourceStream("desktop.zip")) {
            if(stream!=null)using(var archive=new ZipArchive(stream,ZipArchiveMode.Read)) {
                foreach(var entry in archive.Entries) {
                    string dest=DesktopPayloadPath(installDir,entry.FullName);
                    if(entry.Name.Length==0){
                        parentDirs.Add(dest);
                        continue;
                    }
                    if(File.Exists(dest))File.Delete(dest);
                    string parent = Path.GetDirectoryName(dest);
                    if (!string.IsNullOrEmpty(parent)) parentDirs.Add(parent);
                }
            }
        }
        foreach (string resource in payload.GetManifestResourceNames()) {
            string name = resource.StartsWith("payload.") ? resource.Substring(8) : resource;
            if (Path.GetFileName(name) != name) continue;
            string file = Path.Combine(installDir, name);
            if (File.Exists(file)) File.Delete(file);
        }
        foreach (string dir in parentDirs.OrderByDescending(d => d.Length)) {
            PruneEmptyAncestors(dir, installDir);
        }
    }

    // Squirrel's per-user install lives in %LOCALAPPDATA%\gnomcode. Windows paths are case-insensitive, so the
    // default install dir %LOCALAPPDATA%\Gnomcode can be the SAME folder. Cleanup therefore only ever deletes
    // Squirrel-owned names (Update.exe, packages, app-*, gnomcode-desktop.exe) and only runs before extraction.
    private static bool IsLegacySquirrelKey(RegistryKey sub, string subName, bool matchInstallLocation) {
        string uninstallStr = (sub.GetValue("UninstallString") as string) ?? "";
        string quietStr = (sub.GetValue("QuietUninstallString") as string) ?? "";
        string displayName = (sub.GetValue("DisplayName") as string) ?? "";
        bool isSquirrel = uninstallStr.IndexOf("Update.exe", StringComparison.OrdinalIgnoreCase) >= 0
            || quietStr.IndexOf("Update.exe", StringComparison.OrdinalIgnoreCase) >= 0;
        bool isNoyce = subName.IndexOf("gnomcode", StringComparison.OrdinalIgnoreCase) >= 0
            || displayName.IndexOf("gnomcode", StringComparison.OrdinalIgnoreCase) >= 0;
        if (!isNoyce && matchInstallLocation) {
            string installLoc = (sub.GetValue("InstallLocation") as string) ?? "";
            isNoyce = installLoc.IndexOf("gnomcode", StringComparison.OrdinalIgnoreCase) >= 0;
        }
        return isSquirrel && isNoyce;
    }

    public static string FindSquirrelInstallDir(RegistryKey user, string localAppData) {
        using (RegistryKey uninstallRoot = user.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall")) {
            if (uninstallRoot != null) {
                foreach (string subName in uninstallRoot.GetSubKeyNames()) {
                    using (RegistryKey sub = uninstallRoot.OpenSubKey(subName)) {
                        if (sub == null || !IsLegacySquirrelKey(sub, subName, true)) continue;
                        string installLoc = (sub.GetValue("InstallLocation") as string) ?? "";
                        if (!string.IsNullOrEmpty(installLoc) && File.Exists(Path.Combine(installLoc, "Update.exe"))) {
                            return installLoc;
                        }
                        string fromUninstall = ExtractExeDirectory((sub.GetValue("UninstallString") as string) ?? "", "Update.exe");
                        if (!string.IsNullOrEmpty(fromUninstall) && File.Exists(Path.Combine(fromUninstall, "Update.exe"))) {
                            return fromUninstall;
                        }
                    }
                }
            }
        }
        if (!string.IsNullOrEmpty(localAppData)) {
            string defaultSquirrel = Path.Combine(localAppData, "gnomcode");
            if (File.Exists(Path.Combine(defaultSquirrel, "Update.exe"))) {
                return defaultSquirrel;
            }
        }
        return null;
    }

    private static string ExtractExeDirectory(string commandLine, string exeName) {
        if (string.IsNullOrEmpty(commandLine)) return null;
        int idx = commandLine.IndexOf(exeName, StringComparison.OrdinalIgnoreCase);
        if (idx < 0) return null;
        string prefix = commandLine.Substring(0, idx + exeName.Length).Trim();
        if (prefix.StartsWith("\"")) prefix = prefix.Substring(1);
        int quote = prefix.IndexOf('"');
        if (quote >= 0) prefix = prefix.Substring(0, quote);
        try { return Path.GetDirectoryName(Path.GetFullPath(prefix)); } catch { return null; }
    }

    // Resolves a .lnk target via the Windows shell. Returns null when it cannot be read, so callers leave the file alone.
    private static string ReadShortcutTarget(string lnkPath) {
        try {
            Type shellType = Type.GetTypeFromProgID("WScript.Shell");
            if (shellType == null) return null;
            object shell = Activator.CreateInstance(shellType);
            object link = shellType.InvokeMember("CreateShortcut", System.Reflection.BindingFlags.InvokeMethod, null, shell, new object[] { lnkPath });
            return link.GetType().InvokeMember("TargetPath", System.Reflection.BindingFlags.GetProperty, null, link, null) as string;
        } catch { return null; }
    }

    private static bool IsUnder(string path, string root) {
        if (string.IsNullOrEmpty(path) || string.IsNullOrEmpty(root)) return false;
        string r = Path.GetFullPath(root).TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar) + Path.DirectorySeparatorChar;
        try { return Path.GetFullPath(path).StartsWith(r, StringComparison.OrdinalIgnoreCase); } catch { return false; }
    }

    // Deletes only shortcuts whose target points into the Squirrel install, in the folder and its immediate subfolders.
    private static void RemoveSquirrelShortcutsIn(string folder, string squirrelDir, List<string> leftovers, bool pruneEmpty) {
        if (string.IsNullOrEmpty(folder) || !Directory.Exists(folder)) return;
        string[] files;
        try { files = Directory.GetFiles(folder, "*.lnk"); } catch { return; }
        foreach (string lnk in files) {
            if (!IsUnder(ReadShortcutTarget(lnk), squirrelDir)) continue;
            try { File.Delete(lnk); } catch (Exception ex) { leftovers.Add("the old shortcut " + lnk + " (" + ex.Message + ")"); }
        }
        if (pruneEmpty) {
            try { if (Directory.GetFileSystemEntries(folder).Length == 0) Directory.Delete(folder, false); } catch {}
        }
    }

    public static void RemoveLegacySquirrelShortcuts(string squirrelDir, string desktopDir, string startMenuProgramsDir, List<string> leftovers) {
        RemoveSquirrelShortcutsIn(desktopDir, squirrelDir, leftovers, false);
        RemoveSquirrelShortcutsIn(startMenuProgramsDir, squirrelDir, leftovers, false);
        if (!string.IsNullOrEmpty(startMenuProgramsDir) && Directory.Exists(startMenuProgramsDir)) {
            foreach (string sub in Directory.GetDirectories(startMenuProgramsDir)) {
                bool hadSquirrel = false;
                foreach (string lnk in Directory.GetFiles(sub, "*.lnk")) {
                    if (IsUnder(ReadShortcutTarget(lnk), squirrelDir)) { hadSquirrel = true; break; }
                }
                if (hadSquirrel) RemoveSquirrelShortcutsIn(sub, squirrelDir, leftovers, true);
            }
        }
    }

    // Removes a legacy Squirrel install. Returns true when one was found; anything that could not be removed is
    // described in plain English in `leftovers` so the caller can tell the user what to do.
    public static bool UninstallLegacySquirrel(RegistryKey user, string localAppData, string desktopDir, string startMenuProgramsDir, List<string> leftovers) {
        string squirrelDir = FindSquirrelInstallDir(user, localAppData);
        if (string.IsNullOrEmpty(squirrelDir)) return false;

        StopNoyceProcesses(squirrelDir, squirrelDir);

        string updateExe = Path.Combine(squirrelDir, "Update.exe");
        if (File.Exists(updateExe)) {
            try {
                using (Process p = Process.Start(new ProcessStartInfo {
                    FileName = updateExe,
                    Arguments = "--uninstall -s",
                    UseShellExecute = false,
                    CreateNoWindow = true,
                    WindowStyle = ProcessWindowStyle.Hidden
                })) {
                    if (p != null && !p.WaitForExit(8000)) leftovers.Add("the old uninstaller (Update.exe) is still running");
                }
            } catch (Exception ex) {
                leftovers.Add("the old uninstaller could not start (" + ex.Message + ")");
            }
        }

        // Remove Squirrel uninstall registry entries so Windows does not show two Noyce entries.
        using (RegistryKey uninstallRoot = user.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall", true)) {
            if (uninstallRoot != null) {
                var toRemove = new List<string>();
                foreach (string subName in uninstallRoot.GetSubKeyNames()) {
                    using (RegistryKey sub = uninstallRoot.OpenSubKey(subName)) {
                        if (sub != null && IsLegacySquirrelKey(sub, subName, false)) toRemove.Add(subName);
                    }
                }
                foreach (string subName in toRemove) {
                    try { uninstallRoot.DeleteSubKeyTree(subName, false); }
                    catch (Exception ex) { leftovers.Add("the old Add or Remove Programs entry '" + subName + "' (" + ex.Message + ")"); }
                }
            }
        }

        RemoveLegacySquirrelShortcuts(squirrelDir, desktopDir, startMenuProgramsDir, leftovers);

        // Clean up Squirrel-owned files and app-* folders; never touch ~/.noyce, ~/.gnomcode or unrelated files.
        foreach (string file in new[] { "Update.exe", "SquirrelSetup.log", "gnomcode-desktop.exe" }) {
            string p = Path.Combine(squirrelDir, file);
            try { if (File.Exists(p)) File.Delete(p); }
            catch (Exception ex) { leftovers.Add(p + " is in use (" + ex.Message + ")"); }
        }
        try {
            string packages = Path.Combine(squirrelDir, "packages");
            if (Directory.Exists(packages)) Directory.Delete(packages, true);
        } catch (Exception ex) { leftovers.Add("the old packages folder is in use (" + ex.Message + ")"); }
        try {
            foreach (string appDir in Directory.GetDirectories(squirrelDir, "app-*")) {
                try { Directory.Delete(appDir, true); }
                catch (Exception ex) { leftovers.Add(appDir + " is in use (" + ex.Message + ")"); }
            }
        } catch {}

        return true;
    }

    public static void StopNoyceProcesses(string installDir, string squirrelDir) {
        var roots = new List<string>();
        if (!string.IsNullOrEmpty(installDir)) {
            roots.Add(Path.GetFullPath(installDir).TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar) + Path.DirectorySeparatorChar);
        }
        if (!string.IsNullOrEmpty(squirrelDir)) {
            string sqRoot = Path.GetFullPath(squirrelDir).TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar) + Path.DirectorySeparatorChar;
            if (!roots.Contains(sqRoot, StringComparer.OrdinalIgnoreCase)) roots.Add(sqRoot);
        }
        int selfPid = Process.GetCurrentProcess().Id;
        foreach (Process process in Process.GetProcesses()) {
            try {
                if (process.Id == selfPid) continue;
                string name = process.ProcessName;
                if (!String.Equals(name, "noyce-desktop", StringComparison.OrdinalIgnoreCase)
                    && !String.Equals(name, "noyce", StringComparison.OrdinalIgnoreCase)
                    && !String.Equals(name, "gnomcode-desktop", StringComparison.OrdinalIgnoreCase)
                    && !String.Equals(name, "gnomcode", StringComparison.OrdinalIgnoreCase)
                    && !String.Equals(name, "Update", StringComparison.OrdinalIgnoreCase)) {
                    continue;
                }
                string exe = process.MainModule.FileName;
                bool underRoot = roots.Any(r => exe.StartsWith(r, StringComparison.OrdinalIgnoreCase));
                if (underRoot) {
                    process.Kill();
                    process.WaitForExit(3000);
                }
            } catch {} finally { process.Dispose(); }
        }
        StopTrayProcesses(installDir);
    }

    public static void StopTrayProcesses(string installDir) {
        string tray = Path.Combine(installDir, "tray.ps1").Replace("'", "''");
        string profile = Path.Combine(installDir, "AppProfile").Replace("'", "''");
        string installRoot = (Path.GetFullPath(installDir).TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar) + Path.DirectorySeparatorChar).Replace("'", "''");
        string script = "Get-CimInstance Win32_Process | Where-Object { $_.ProcessId -ne $PID -and $_.CommandLine -and ((($_.Name -eq 'powershell.exe' -or $_.Name -eq 'pwsh.exe') -and $_.CommandLine.IndexOf('" + tray + "', [StringComparison]::OrdinalIgnoreCase) -ge 0) -or (($_.Name -eq 'msedge.exe' -or $_.Name -eq 'chrome.exe') -and $_.CommandLine.IndexOf('" + profile + "', [StringComparison]::OrdinalIgnoreCase) -ge 0) -or (($_.Name -eq 'noyce.exe' -or $_.Name -eq 'gnomcode.exe') -and $_.ExecutablePath -and $_.ExecutablePath.StartsWith('" + installRoot + "', [StringComparison]::OrdinalIgnoreCase) -and $_.CommandLine.IndexOf('pty-host', [StringComparison]::OrdinalIgnoreCase) -ge 0)) } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }";
        using (Process cleanup = Process.Start(new ProcessStartInfo {
            FileName = "powershell.exe", Arguments = "-NoProfile -EncodedCommand " + Convert.ToBase64String(System.Text.Encoding.Unicode.GetBytes(script)),
            UseShellExecute = false, CreateNoWindow = true, WindowStyle = ProcessWindowStyle.Hidden
        })) { if (cleanup != null) cleanup.WaitForExit(5000); }
    }

    public static string AutostartCommand(string installDir) {
        string desktop = Path.Combine(installDir, "desktop", "noyce-desktop.exe");
        if (File.Exists(desktop)) {
            return "\"" + desktop + "\" --background";
        }
        return "wscript.exe \"" + Path.Combine(installDir, "run-tray.vbs") + "\"";
    }

    public static bool IsAutostartEnabled(RegistryKey user) {
        using (RegistryKey key = user.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Run")) {
            object raw = key != null ? key.GetValue("Gnomcode") : null;
            if (!(raw is string) || String.IsNullOrEmpty(((string)raw).Trim())) return false;
        }
        using (RegistryKey approved = user.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run")) {
            object raw = approved != null ? approved.GetValue("Gnomcode") : null;
            byte[] state = raw as byte[];
            if (state != null && state.Length > 0 && (state[0] & 1) == 1) return false;
        }
        return true;
    }

    public static void ConfigureAutostart(RegistryKey user, string installDir, bool enabled) {
        using (RegistryKey key = user.CreateSubKey(@"Software\Microsoft\Windows\CurrentVersion\Run")) {
            if (key != null) {
                if (enabled) key.SetValue("Gnomcode", AutostartCommand(installDir));
                else key.DeleteValue("Gnomcode", false);
            }
        }
        if (enabled) {
            using (RegistryKey approved = user.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run", true)) {
                if (approved != null) approved.DeleteValue("Gnomcode", false);
            }
        }
    }

    public static void ConfigureExplorer(RegistryKey user, string installDir, bool enabled) {
        foreach (string target in new[] { @"Directory\shell\Gnomcode", @"Directory\Background\shell\Gnomcode" }) {
            string path = @"Software\Classes\" + target;
            if (!enabled) { user.DeleteSubKeyTree(path, false); continue; }
            using (RegistryKey key = user.CreateSubKey(path)) {
                key.SetValue("", "Open with Noyce");
                key.SetValue("Icon", "\"" + Path.Combine(installDir, "noyce.ico") + "\"");
                using (RegistryKey command = key.CreateSubKey("command")) {
                    string powershell = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.System), @"WindowsPowerShell\v1.0\powershell.exe");
                    command.SetValue("", "\"" + powershell + "\" -NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File \"" + Path.Combine(installDir, "open-folder.ps1") + "\" -Folder \"" + (target.Contains("Background") ? "%V" : "%1") + "\\.\"");
                }
            }
        }
    }
}

public class UninstallForm : Form
{
    private Label lblTitle;
    private Label lblStatus;
    private BrandProgressBar progressBar;
    private System.Windows.Forms.Timer timer;
    private int step = 0;
    private string installDir;
    private bool isQuiet;

    [DllImport("user32.dll")]
    public static extern int SendMessage(IntPtr hWnd, int Msg, int wParam, int lParam);
    [DllImport("user32.dll")]
    public static extern bool ReleaseCapture();

    public UninstallForm(bool quiet)
    {
        this.isQuiet = quiet;
        installDir = Path.GetDirectoryName(Assembly.GetExecutingAssembly().Location);

        this.FormBorderStyle = FormBorderStyle.None;
        this.StartPosition = FormStartPosition.CenterScreen;
        this.Size = new Size(480, 240);
        this.BackColor = Color.FromArgb(7, 7, 8); // #070708
        this.ForeColor = Color.FromArgb(246, 247, 248); // #f6f7f8
        this.DoubleBuffered = true;
        this.Text = "Noyce";

        this.MouseDown += (s, e) => {
            if (e.Button == MouseButtons.Left) {
                ReleaseCapture();
                SendMessage(Handle, 0xA1, 0x2, 0);
            }
        };

        lblTitle = new Label();
        lblTitle.Text = "Uninstall Noyce";
        lblTitle.Font = new Font("Segoe UI", 14, FontStyle.Bold);
        lblTitle.ForeColor = Color.White;
        lblTitle.Location = new Point(88, 38);
        lblTitle.AutoSize = true;
        this.Controls.Add(lblTitle);

        Label lblSub = new Label();
        lblSub.Text = "Removing native engine, tray services, and shortcuts...";
        lblSub.Font = new Font("Segoe UI", 9.0f, FontStyle.Regular);
        lblSub.ForeColor = Color.FromArgb(169, 180, 194);
        lblSub.Location = new Point(90, 70);
        lblSub.AutoSize = true;
        this.Controls.Add(lblSub);

        lblStatus = new Label();
        lblStatus.Text = "Preparing uninstallation...";
        lblStatus.Font = new Font("Segoe UI", 9.0f, FontStyle.Regular);
        lblStatus.ForeColor = Color.FromArgb(255, 97, 119); // Red-tinted status
        lblStatus.Location = new Point(36, 125);
        lblStatus.Size = new Size(408, 22);
        this.Controls.Add(lblStatus);

        progressBar = new BrandProgressBar();
        progressBar.Location = new Point(36, 152);
        progressBar.Size = new Size(408, 14);
        progressBar.Style = ProgressBarStyle.Continuous;
        progressBar.Value = 10;
        this.Controls.Add(progressBar);

        timer = new System.Windows.Forms.Timer();
        timer.Interval = 140;
        DeviceTheme.Apply(this);
        timer.Tick += OnTick;
        timer.Start();
    }

    protected override void OnPaint(PaintEventArgs e)
    {
        base.OnPaint(e);
        Graphics g = e.Graphics;
        g.SmoothingMode = SmoothingMode.AntiAlias;

        using (Pen p = new Pen(Color.FromArgb(36, 36, 40), 1.5f)) {
            g.DrawRectangle(p, 0, 0, this.Width - 1, this.Height - 1);
        }

        using (Stream mark = Assembly.GetExecutingAssembly().GetManifestResourceStream("noyce-mark.png")) {
            if (mark != null) using (Image image = Image.FromStream(mark)) g.DrawImage(image, 36, 34, 42, 42);
        }
    }

    private void OnTick(object sender, EventArgs e)
    {
        step++;
        if (step == 2) {
            lblStatus.Text = "Stopping Noyce processes...";
            progressBar.Value = 25;
            KillNoyceProcesses();
            ClearNoyceOwnedCredentialsAndUiState();
        } else if (step == 4) {
            lblStatus.Text = "Removing autostart and environment settings...";
            progressBar.Value = 50;
            RemoveAutostartAndPath();
        } else if (step == 6) {
            lblStatus.Text = "Removing desktop and Start menu shortcuts...";
            progressBar.Value = 75;
            RemoveShortcuts();
        } else if (step == 8) {
            lblStatus.Text = "Unregistering from Windows Add or Remove Programs...";
            progressBar.Value = 90;
            RemoveUninstallRegistration();
        } else if (step == 10) {
            lblStatus.Text = "Purging installation files...";
            progressBar.Value = 100;
            ScheduleFileCleanup();
        } else if (step == 12) {
            timer.Stop();
            if (!isQuiet) {
                MessageBox.Show("Noyce was successfully uninstalled from your computer.", "Noyce Uninstall", MessageBoxButtons.OK, MessageBoxIcon.Information);
            }
            this.Close();
        }
    }

    private void KillNoyceProcesses()
    {
        try {
            InstallerIntegration.StopNoyceProcesses(installDir, null);
        } catch {}
    }

    private void ClearNoyceOwnedCredentialsAndUiState()
    {
        // Clear only Noyce-owned auth/pairing/session state and Electron UI partition
        // so a reinstall starts with fresh onboarding instead of silently reconnecting.
        // Never touch state.db, config.toml, or provider histories (~/.claude, ~/.codex, etc.).
        try {
            string userProfile = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
            string[] dataRoots = new string[] {
                Path.Combine(userProfile, ".noyce"),
                Path.Combine(userProfile, ".gnomcode"),
                Path.Combine(userProfile, ".spawnt")
            };
            string[] ownedAuthFiles = new string[] {
                "session.json",
                "session.json.lock",
                "daemon.json",
                "daemon.lock"
            };
            foreach (string root in dataRoots) {
                if (!Directory.Exists(root)) continue;
                foreach (string name in ownedAuthFiles) {
                    string p = Path.Combine(root, name);
                    try { if (File.Exists(p)) File.Delete(p); } catch {}
                }
                string devicesDir = Path.Combine(root, "remote-devices");
                try { if (Directory.Exists(devicesDir)) Directory.Delete(devicesDir, true); } catch {}
            }

            string appData = Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData);
            string[] electronStateDirs = new string[] {
                Path.Combine(appData, @"gnomcode-desktop\Partitions\gnomcode-local"),
                Path.Combine(appData, @"gnomcode-desktop\Local Storage")
            };
            foreach (string dir in electronStateDirs) {
                try { if (Directory.Exists(dir)) Directory.Delete(dir, true); } catch {}
            }
        } catch {}
    }

    private void RemoveAutostartAndPath()
    {
        try {
            InstallerIntegration.ConfigureAutostart(Registry.CurrentUser, installDir, false);
            using (RegistryKey approved = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run", true)) {
                if (approved != null) approved.DeleteValue("Gnomcode", false);
            }
        } catch {}

        try {
            string curPath = Environment.GetEnvironmentVariable("Path", EnvironmentVariableTarget.User) ?? "";
            if (curPath.Contains(installDir)) {
                string[] parts = curPath.Split(new char[] { ';' }, StringSplitOptions.RemoveEmptyEntries);
                string newPath = "";
                foreach (string part in parts) {
                    if (!String.Equals(part.Trim(), installDir.Trim(), StringComparison.OrdinalIgnoreCase)) {
                        newPath += (newPath.Length > 0 ? ";" : "") + part;
                    }
                }
                Environment.SetEnvironmentVariable("Path", newPath, EnvironmentVariableTarget.User);
            }
        } catch {}
    }

    private void RemoveShortcuts()
    {
        try {
            foreach (string name in new[] { "Noyce.lnk", "Gnomcode.lnk" }) {
                string desktopLnk = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), name);
                if (File.Exists(desktopLnk)) File.Delete(desktopLnk);
                string startLnk = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), @"Microsoft\Windows\Start Menu\Programs", name);
                if (File.Exists(startLnk)) File.Delete(startLnk);
            }
        } catch {}
    }

    private void RemoveUninstallRegistration()
    {
        try {
            InstallerIntegration.ConfigureExplorer(Registry.CurrentUser, installDir, false);
            Registry.CurrentUser.DeleteSubKeyTree(@"Software\Classes\AppUserModelId\app.gnomcode.desktop",false);
            Registry.CurrentUser.DeleteSubKeyTree(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\Gnomcode", false);
        } catch {}
    }

    private void ScheduleFileCleanup()
    {
        try {
            // Remove only shipped files; never recursively delete a user-selected directory.
            string currentExe = Path.GetFullPath(Assembly.GetExecutingAssembly().Location);
            if (!String.Equals(Path.GetFileName(currentExe), "Noyce-Uninstall.exe", StringComparison.OrdinalIgnoreCase)) return;
            InstallerIntegration.RemovePayloadFiles(Assembly.GetExecutingAssembly(), installDir);
            string cleanup = "Start-Sleep -Seconds 2; Remove-Item -LiteralPath '" + currentExe.Replace("'", "''") + "' -Force; if (-not (Get-ChildItem -LiteralPath '" + installDir.Replace("'", "''") + "' -Force)) { Remove-Item -LiteralPath '" + installDir.Replace("'", "''") + "' }";
            Process.Start(new ProcessStartInfo {
                FileName = "powershell.exe",
                Arguments = "-NoProfile -EncodedCommand " + Convert.ToBase64String(System.Text.Encoding.Unicode.GetBytes(cleanup)),
                UseShellExecute = false,
                CreateNoWindow = true,
                WindowStyle = ProcessWindowStyle.Hidden
            });
        } catch {}
    }
}

public class Program
{
    [STAThread]
    static void Main(string[] args)
    {
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);

        string exeName = Process.GetCurrentProcess().MainModule.FileName;
        bool isUninstall = false;
        bool isQuiet = false;
        bool isPreview = false;

        foreach (string arg in args) {
            string a = arg.ToLowerInvariant();
            if (a == "--preview") isPreview = true;
            if (a == "--uninstall" || a == "/uninstall" || a == "-uninstall") {
                isUninstall = true;
            }
            if (a == "--quiet" || a == "/quiet" || a == "-quiet" || a == "-q" || a == "/q") {
                isQuiet = true;
            }
        }

        if (exeName.ToLowerInvariant().Contains("uninstall")) {
            isUninstall = true;
        }

        if (isUninstall) {
            if (!String.Equals(Path.GetFileName(exeName), "Noyce-Uninstall.exe", StringComparison.OrdinalIgnoreCase)) {
                MessageBox.Show("Use Installed apps in Windows Settings to uninstall Noyce.", "Noyce Setup", MessageBoxButtons.OK, MessageBoxIcon.Information);
                Environment.ExitCode = 1;
                return;
            }
            if (!isQuiet) {
                DialogResult dr = MessageBox.Show(
                    "Are you sure you want to completely remove Noyce from your computer?",
                    "Noyce Uninstall",
                    MessageBoxButtons.YesNo,
                    MessageBoxIcon.Question
                );
                if (dr != DialogResult.Yes) {
                    return;
                }
            }
            Application.Run(new UninstallForm(isQuiet));
        } else {
            SetupForm form = new SetupForm(isPreview);
            if (isQuiet && !isPreview) {
                form.Shown += (s, e) => {
                    Control[] found = form.Controls.Find("installButton", true);
                    if (found.Length == 1 && found[0] is Button) ((Button)found[0]).PerformClick();
                };
            }
            Application.Run(form);
        }
    }
}
