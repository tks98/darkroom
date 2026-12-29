using System.Diagnostics;
using System.Text;
using System.Text.Json;

namespace Darkroom;

internal readonly record struct ReviewCard(string Caption, JsonElement Jpeg, bool Warning);

internal static class Engine
{
    internal static string Duration(TimeSpan elapsed)
    {
        long hours = elapsed.Ticks / TimeSpan.TicksPerHour;
        var clock = elapsed.ToString(@"mm\:ss", System.Globalization.CultureInfo.InvariantCulture);
        return hours == 0 ? clock : $"{hours}:{clock}";
    }

    // The review response can be tens of MiB. Keep the pipe read, JSON parse
    // and one-pass indexing off the dispatcher. No UI events on this request.
    internal static Task<ReviewCard[]> ReadReview(object snapshot, CancellationToken token) =>
        Task.Run(async () => {
            var review = await Run(["--session"], snapshot, _ => { }, token);
            return IndexCards(review.GetProperty("cards"), token);
        }, token);

    internal static ReviewCard[] IndexCards(JsonElement cards, CancellationToken token)
    {
        var result = new ReviewCard[cards.GetArrayLength()];
        int i = 0;
        foreach (var card in cards.EnumerateArray()) {
            token.ThrowIfCancellationRequested();
            result[i++] = new(card.GetProperty("caption").GetString() ?? "",
                card.GetProperty("jpeg"), card.GetProperty("warning").GetBoolean());
        }
        return result;
    }

    // Killing the helper mid-line yields a truncated final JSON string. Ignore
    // it during cancellation so Run still drains both pipes and waits for exit.
    internal static JsonElement ParseScan(string line, CancellationToken token) =>
        token.IsCancellationRequested ? default : JsonSerializer.Deserialize<JsonElement>(line.AsSpan(6));

    // A single request owns its process. Arguments and JSON stay separate,
    // including for paths containing whitespace and non-ASCII characters.
    internal static async Task<JsonElement> Run(string[] args, object? request,
        Action<string> report, CancellationToken token)
    {
        var path = Path.Combine(AppContext.BaseDirectory, "engine");
        var start = new ProcessStartInfo(Path.Combine(path, "workspace.exe"))
        {
            WorkingDirectory = path, UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardInput = true, RedirectStandardOutput = true,
            RedirectStandardError = true, StandardInputEncoding = new UTF8Encoding(false),
            StandardOutputEncoding = Encoding.UTF8, StandardErrorEncoding = Encoding.UTF8
        };
        token.ThrowIfCancellationRequested();
        foreach (var arg in args) start.ArgumentList.Add(arg);
        bool setup = args is ["--setup", _];
        if (setup) start.ArgumentList.Add("--watch-stdin");
        using var proc = Process.Start(start) ?? throw new IOException("Could not start the processing engine.");
        using var cancel = token.Register(() =>
        {
            try
            {
                // EOF lets the installer clean its own partial. The setup helper
                // bounds stalled network requests even if the window closes.
                if (setup) proc.StandardInput.Close();
                else if (!proc.HasExited) proc.Kill(entireProcessTree: true);
            }
            catch (InvalidOperationException) { }
            catch (IOException) when (setup) { }
        });
        var errors = proc.StandardError.ReadToEndAsync();
        JsonElement result = default;
        try {
            if (request != null) await proc.StandardInput.WriteAsync(JsonSerializer.Serialize(request));
            if (!setup) proc.StandardInput.Close();
        } catch (IOException) when (token.IsCancellationRequested && !setup) {
            // A cancellation can break the input pipe before the exit barrier.
            await proc.WaitForExitAsync();
            throw new OperationCanceledException(token);
        }
        while (await proc.StandardOutput.ReadLineAsync() is string line)
        {
            if (line.StartsWith("@scan ")) result = ParseScan(line, token);
            else if (line.StartsWith("@stage ") || line.StartsWith("@progress ") ||
                     line.StartsWith("bge backend: ") || line.StartsWith("denoise backend: ") ||
                     line.StartsWith("deconvolution backend: ")) report(line);
        }
        await proc.WaitForExitAsync();
        var diagnostic = (await errors).Trim().Split('\n').Last();
        token.ThrowIfCancellationRequested();
        if (proc.ExitCode != 0)
            throw new IOException(diagnostic.Length > 0 ? diagnostic : "Processing failed. Check your files and free disk space.");
        return result;
    }
}

// Only cancellable previews, looks and suggestions use this queue. Snapshot
// the controls first so process launch and large JSON replies stay off the UI
// thread. Cancelling requests termination, the slot waits for actual exit.
internal sealed class EditorReader
{
    private readonly SemaphoreSlim slot = new(1, 1);

    internal async Task<JsonElement> Run(object snapshot, CancellationToken token)
    {
        await slot.WaitAsync(token).ConfigureAwait(false);
        try {
            return await Task.Run(() => Engine.Run(["--editor"], snapshot, _ => { }, token), token)
                .ConfigureAwait(false);
        } finally { slot.Release(); }
    }

    internal async Task Drain()
    {
        await slot.WaitAsync().ConfigureAwait(false);
        slot.Release();
    }
}
