using System;
using System.Threading;
using System.Windows;
using System.Windows.Threading;
using RadioApp.Models;
using RadioApp.Services;
using RadioApp.ViewModels;

namespace RadioApp;

public partial class App : Application
{
	private Mutex? _singleInstance;

	protected override void OnStartup(StartupEventArgs e)
	{
		AppDomain.CurrentDomain.UnhandledException += CurrentDomain_UnhandledException;
		DispatcherUnhandledException += App_DispatcherUnhandledException;

		if (StationGuard.RunIfGuard(e.Args)) Environment.Exit(0);

		// Graphics drivers come and go as Remote Desktop connects and disconnects; drawing without them avoids that.
		System.Windows.Media.RenderOptions.ProcessRenderMode = System.Windows.Interop.RenderMode.SoftwareOnly;

		// Two copies would play over each other and fight for the library and the stream login.
		if (!AppPaths.IsOverridden)
		{
			_singleInstance = new Mutex(initiallyOwned: true, @"Local\RadioAppStudio.SingleInstance", out bool first);
			if (!first && StationGuard.IsResuming) Environment.Exit(0); // somebody already started it again
			if (!first)
			{
				MessageBox.Show(
					"RadioApp Studio is already running. If you cannot see its window, look for its icon next to the clock.",
					AppVersionInfo.ProductName, MessageBoxButton.OK, MessageBoxImage.Information);
				Environment.Exit(0);
			}
		}
		base.OnStartup(e);
	}

	private void App_DispatcherUnhandledException(object sender, DispatcherUnhandledExceptionEventArgs e)
	{
		LogService.Error("Fatal", "Unhandled UI exception", e.Exception);
		e.Handled = true;

		if (MainWindow is { IsLoaded: true })
		{
			// On air there may be nobody at the desk to close a dialog, so report it in the status line.
			if (MainWindow.DataContext is MainViewModel vm)
			{
				vm.ReportError($"Something went wrong: {e.Exception.Message} (details in the log)");
			}
			return;
		}

		// The window never opened: staying alive would leave an invisible process behind.
		if (!AppPaths.IsOverridden && !StationGuard.IsResuming)
		{
			MessageBox.Show(
				$"RadioApp Studio could not start:\n{e.Exception.Message}\n\nDetails were logged to:\n{LogService.CurrentLogFile}",
				"RadioApp Studio Error", MessageBoxButton.OK, MessageBoxImage.Error);
		}
		Environment.Exit(1);
	}

	private void CurrentDomain_UnhandledException(object sender, UnhandledExceptionEventArgs e)
	{
		if (e.ExceptionObject is Exception ex)
		{
			LogService.Error("Fatal", "Unhandled background exception", ex);
		}
		else
		{
			LogService.Error("Fatal", $"Unhandled non-exception object: {e.ExceptionObject}");
		}
	}
}
