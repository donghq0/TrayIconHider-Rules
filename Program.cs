using System;
using System.Windows.Forms;

namespace TrayIconHider
{
    internal static class Program
    {
        [STAThread]
        private static void Main()
        {
            // WinForms owns the message loop; no background service or startup
            // registration is created by this application.
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            Application.Run(new MainForm());
        }
    }
}
