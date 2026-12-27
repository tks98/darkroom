using System.Security.Cryptography;
using System.Text;
using System.Text.Json;

namespace Darkroom;

// Write the request before launching the helper. Only Rust can authorize resuming
// it, using the checkpoint, source selection and recipe in the work directory.
internal sealed record Project(string Work, string Title, string? Source = null,
    string? Group = null, string? Digest = null, string? Look = null, string? Id = null,
    bool Finished = true, string? Parent = null, string? Mode = null, string? ImageMode = null, int[]? Excluded = null)
{
    internal static string Root
    {
        get
        {
            var pictures = Environment.GetFolderPath(Environment.SpecialFolder.MyPictures);
            if (string.IsNullOrWhiteSpace(pictures)) throw new IOException("Your Pictures folder is unavailable.");
            return Path.Combine(pictures, "Darkroom");
        }
    }

    private static string Index => Path.Combine(Environment.GetFolderPath(
        Environment.SpecialFolder.LocalApplicationData), "darkroom", "library");
    private static string RecordPath(string work) => Path.Combine(Index,
        Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(Path.GetFullPath(work).ToUpperInvariant()))) + ".json");

    internal static Project New(string source, JsonElement scan, string look, string? parent, string mode, int[] excluded)
    {
        string id = Guid.NewGuid().ToString("N");
        bool image = scan.TryGetProperty("imageFormat", out _);
        return new(Path.Combine(Root, $"Session-{DateTime.Now:yyyyMMdd-HHmmss}-{id}"),
            scan.GetProperty("target").GetString()!, source, image ? null : scan.GetProperty("group").GetString(),
            scan.GetProperty("digest").GetString(), look, id, false, parent, image ? null : mode, image ? mode : null, excluded.Length == 0 ? null : excluded);
    }

    internal void Save()
    {
        Directory.CreateDirectory(Index);
        string file = RecordPath(Work);
        string temp = file + "." + Guid.NewGuid().ToString("N");
        try
        {
            using (var stream = new FileStream(temp, FileMode.CreateNew, FileAccess.Write, FileShare.None))
            {
                JsonSerializer.Serialize(stream, this);
                stream.Flush(true);
            }
            File.Move(temp, file, true);
        }
        finally { File.Delete(temp); }
    }

    // Records compare arrays by reference. Recovery must compare the saved indices.
    internal bool Matches(Project? saved) => saved != null &&
        this == (saved with { Excluded = Excluded }) &&
        (Excluded ?? []).SequenceEqual(saved.Excluded ?? []);

    internal void ForgetUnstarted()
    {
        if (!Finished && !HasCheckpoint && Matches(Find(Work))) File.Delete(RecordPath(Work));
    }

    internal bool HasFinals => File.Exists(Path.Combine(Work, "final.jpg")) &&
        File.Exists(Path.Combine(Work, "final.tif"));
    internal bool HasCheckpoint => File.Exists(Path.Combine(Work, ".darkroom-import.json"));

    internal static Project? Find(string work)
    {
        string file = RecordPath(work);
        if (!File.Exists(file)) return null;
        var item = JsonSerializer.Deserialize<Project>(File.ReadAllBytes(file));
        if (item == null || !string.Equals(item.Work, work, StringComparison.OrdinalIgnoreCase) ||
            string.IsNullOrWhiteSpace(item.Title)) throw new InvalidDataException("Invalid project record.");
        return item;
    }

    internal static List<Project> List()
    {
        var entries = new Dictionary<string, Project>(StringComparer.OrdinalIgnoreCase);
        if (Directory.Exists(Index))
        {
            foreach (string file in Directory.EnumerateFiles(Index, "*.json"))
            {
                try
                {
                    var item = JsonSerializer.Deserialize<Project>(File.ReadAllBytes(file));
                    if (item != null && !string.IsNullOrWhiteSpace(item.Title) &&
                        Path.IsPathFullyQualified(item.Work) && RecordPath(item.Work) == file)
                        entries[item.Work] = item;
                }
                catch (Exception e) when (e is IOException or JsonException or ArgumentException or UnauthorizedAccessException)
                { /* One damaged entry must not hide other projects. */ }
            }
        }
        // Include completed sessions made before the library existed.
        if (Directory.Exists(Root))
            foreach (string path in Directory.EnumerateDirectories(Root))
                if (!entries.ContainsKey(path) && FindLegacy(path) is Project old) entries[path] = old;
        return entries.Values.OrderByDescending(p => File.GetLastWriteTimeUtc(RecordPath(p.Work)))
            .ThenByDescending(p => p.Work).ToList();
    }

    private static Project? FindLegacy(string path)
    {
        var project = new Project(path, Path.GetFileName(path));
        return project.HasFinals ? project : null;
    }

    internal object Request(bool resume) => new
    {
        subs = Source, work = Work, group = Group, digest = Digest, look = Look,
        excluded = Excluded ?? [], parent = Parent, image_mode = ImageMode, separate = false, mode = Mode ?? "recommended", recovery_id = Id, resume
    };
}
