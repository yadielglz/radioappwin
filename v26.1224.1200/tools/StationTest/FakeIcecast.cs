using System;
using System.Collections.Generic;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Threading;

namespace StationTest;

/// <summary>Accepts the station's stream, records it, and can be taken down and brought back.</summary>
public sealed class FakeIcecast
{
	private readonly int _port;
	private readonly List<TcpClient> _clients = new List<TcpClient>();
	private TcpListener? _listener;
	private FileStream? _recording;
	private readonly object _gate = new object();

	public long Bytes;
	public int SourceConnections;
	public string LastTitle = string.Empty;

	public FakeIcecast(int port) => _port = port;

	public void Up()
	{
		var listener = new TcpListener(IPAddress.Loopback, _port);
		listener.Start();
		_listener = listener;
		new Thread(() =>
		{
			while (true)
			{
				TcpClient c;
				try { c = listener.AcceptTcpClient(); } catch (Exception) { return; }
				lock (_clients) _clients.Add(c);
				new Thread(() => { try { Handle(c); } catch (Exception) { } }) { IsBackground = true }.Start();
			}
		}) { IsBackground = true }.Start();
	}

	public void Down()
	{
		_listener?.Stop();
		lock (_clients)
		{
			foreach (TcpClient c in _clients) c.Close();
			_clients.Clear();
		}
	}

	public void StartRecording(string path)
	{
		lock (_gate) { _recording?.Dispose(); _recording = new FileStream(path, FileMode.Create, FileAccess.Write, FileShare.Read); }
	}

	public void StopRecording()
	{
		lock (_gate) { _recording?.Dispose(); _recording = null; }
	}

	private void Handle(TcpClient client)
	{
		using (client)
		{
			NetworkStream s = client.GetStream();
			var buf = new byte[65536];
			int n = s.Read(buf, 0, buf.Length);
			string head = Encoding.UTF8.GetString(buf, 0, n);
			if (head.StartsWith("GET"))
			{
				int i = head.IndexOf("song=", StringComparison.Ordinal);
				if (i > 0) LastTitle = Uri.UnescapeDataString(head[(i + 5)..].Split(' ', '&')[0]);
				s.Write(Encoding.ASCII.GetBytes("HTTP/1.0 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"));
				return;
			}
			Interlocked.Increment(ref SourceConnections);
			s.Write(Encoding.ASCII.GetBytes("HTTP/1.0 200 OK\r\n\r\n"));
			while ((n = s.Read(buf, 0, buf.Length)) > 0)
			{
				Interlocked.Add(ref Bytes, n);
				lock (_gate) _recording?.Write(buf, 0, n);
			}
		}
	}
}
