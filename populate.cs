#:package Bogus@35.6.5
#:property PublishAot=false
#:property JsonSerializerIsReflectionEnabledByDefault=true

// Populates the DMaDBMS API using the endpoints described by the OpenAPI spec.
//
// Requirements: .NET 10+
// Run:
//   dotnet run populate.cs
//   dotnet run populate.cs -- --base-url http://localhost:6200
//   dotnet run populate.cs -- --count 60
//   dotnet run populate.cs -- --no-reset

using System.Net.Http.Headers;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;
using Bogus;

const string DefaultBaseUrl = "http://localhost:6200/api";
const int DefaultRecordCount = 60;
const string SeedPassword = "password123";

// Fixed seed sizes (per requirements).
const int UserCount = 20;
const int ProjectCount = 15;
const int CategoryCount = 25;

var baseUrl = DefaultBaseUrl;
var resetDatabase = true;
var recordCount = DefaultRecordCount; // tasks & discussion posts

for (var i = 0; i < args.Length; i++)
{
    switch (args[i])
    {
        case "--base-url" when i + 1 < args.Length:
            baseUrl = args[++i];
            break;
        case "--count" when i + 1 < args.Length:
            if (!int.TryParse(args[++i], out recordCount) || recordCount < 1)
            {
                Console.Error.WriteLine("--count must be a positive integer.");
                return 2;
            }
            break;
        case "--no-reset":
            resetDatabase = false;
            break;
        case "-h" or "--help":
            PrintUsage();
            return 0;
        default:
            Console.Error.WriteLine($"Unknown argument: {args[i]}");
            PrintUsage();
            return 2;
    }
}

var faker = new Faker();
using var api = new ApiClient(baseUrl);

try
{
    var health = await api.GetAsync<HealthResponse>("/health");
    Console.WriteLine($"API health at {baseUrl}: {health.Status}");
}
catch (Exception ex)
{
    Console.Error.WriteLine($"Cannot reach the API at {baseUrl}: {ex.Message}");
    return 1;
}

try
{
    if (resetDatabase)
    {
        Console.WriteLine("Resetting database...");
        await api.PostEmptyAsync("/db_reset");
    }
    else
    {
        Console.WriteLine("Skipping database reset (--no-reset).");
    }

    // ------------------------------------------------------------------
    // 1. Users.
    // ------------------------------------------------------------------
    Console.WriteLine($"Creating {UserCount} users...");
    var users = new List<UserSeed>();
    var usedUsernames = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

    for (var i = 0; i < UserCount; i++)
    {
        var firstName = faker.Name.FirstName();
        var lastName = faker.Name.LastName();
        var username = CreateUsername(faker, firstName, i, usedUsernames);
        var email = $"{username}@example.com";

        var created = await api.PostAsync<EntityId>("/auth/signup", new SignupDto(
            Email: email,
            Username: username,
            Password: SeedPassword,
            FirstName: firstName,
            SecondName: lastName,
            Bio: faker.Lorem.Sentence(10)));

        users.Add(new UserSeed(created.RequireId(), username));
    }

    // ------------------------------------------------------------------
    // 2. Sessions. Store the access token per user — required for every
    //    data-mutating endpoint below.
    // ------------------------------------------------------------------
    Console.WriteLine($"Creating {users.Count} sessions...");
    var accessTokens = new Dictionary<int, string>();

    foreach (var user in users)
    {
        var session = await api.PostAsync<SessionResponse>("/auth/login", new SigninDto(
            Identity: user.Username,
            Password: SeedPassword));

        if (string.IsNullOrEmpty(session.AccessToken))
        {
            throw new InvalidOperationException(
                $"Login for '{user.Username}' returned an empty access token.");
        }

        accessTokens[user.Id] = session.AccessToken;
    }

    var systemToken = accessTokens[users[0].Id];

    // ------------------------------------------------------------------
    // 3. Categories.
    // ------------------------------------------------------------------
    Console.WriteLine($"Creating {CategoryCount} categories...");
    var categoryIds = new List<int>();
    for (var i = 0; i < CategoryCount; i++)
    {
        var created = await api.PostAsync<EntityId>("/category", new CreateCategoryDto(
            Name: Truncate(faker.Commerce.Categories(1)[0], 24),
            BadgeColor: faker.Random.Int(0, 0xFFFFFF),
            Urgency: faker.Random.Int(1, 10)),
            authToken: systemToken);

        categoryIds.Add(created.RequireId());
    }

    // ------------------------------------------------------------------
    // 4. Statuses — exactly four fixed statuses.
    // ------------------------------------------------------------------
    Console.WriteLine("Creating 4 fixed statuses...");
    var statusSpecs = new (string Key, string Name, bool Ready, bool Pending)[]
    {
        ("backlog",     "Backlog",     false, true),
        ("in_progress", "In Progress", false, false),
        ("in_review",   "In Review",   false, false),
        ("done",        "Done",        true,  false),
    };

    var statusIds = new Dictionary<string, int>();
    var usedStatusColors = new HashSet<int>();

    foreach (var spec in statusSpecs)
    {
        int color;
        do
        {
            color = faker.Random.Int(0, 0xFFFFFF);
        }
        while (!usedStatusColors.Add(color));

        var created = await api.PostAsync<EntityId>("/status", new CreateStatusDto(
            Name: spec.Name,
            Color: color,
            Ready: spec.Ready,
            Pending: spec.Pending),
            authToken: systemToken);

        statusIds[spec.Key] = created.RequireId();
    }

    // ------------------------------------------------------------------
    // 5. Projects. Creating a project auto-adds its manager as a member.
    // ------------------------------------------------------------------
    Console.WriteLine($"Creating {ProjectCount} projects...");
    var projects = new List<ProjectSeed>();
    var projectMemberIds = new Dictionary<int, List<int>>();
    var projectAssigneeIds = new Dictionary<int, List<int>>();
    var now = DateTime.UtcNow;

    for (var i = 0; i < ProjectCount; i++)
    {
        var manager = faker.PickRandom(users);
        var startTime = now
            .AddDays(faker.Random.Int(-30, 30))
            .AddHours(faker.Random.Int(0, 23));
        var deadline = startTime.AddDays(faker.Random.Int(10, 365));

        var created = await api.PostAsync<EntityId>("/project", new CreateProjectDto(
            ManagerId: manager.Id,
            Name: Truncate(faker.Commerce.ProductName(), 64),
            Description: Truncate(faker.Lorem.Sentence(12), 512),
            StartTime: startTime,
            Deadline: deadline),
            authToken: accessTokens[manager.Id]);

        var projectId = created.RequireId();
        projects.Add(new ProjectSeed(projectId, manager.Id, startTime, deadline));
        projectMemberIds[projectId] = [manager.Id];
        projectAssigneeIds[projectId] = [manager.Id];
    }

    Console.WriteLine("Adding project members...");
    var extraMemberCount = 0;
    foreach (var project in projects)
    {
        var managerToken = accessTokens[project.ManagerId];
        var candidates = users
            .Where(user => user.Id != project.ManagerId)
            .ToList();

        var extras = candidates
            .OrderBy(_ => faker.Random.Guid())
            .Take(2)
            .ToList();

        for (var i = 0; i < extras.Count; i++)
        {
            var role = i == 0 ? ProjectRole.Worker : ProjectRole.Observer;
            await api.PostEmptyAsync(
                $"/project/{project.Id}/member",
                new AddMemberDto(MemberId: extras[i].Id, Role: role),
                authToken: managerToken);

            projectMemberIds[project.Id].Add(extras[i].Id);
            if (role != ProjectRole.Observer)
            {
                projectAssigneeIds[project.Id].Add(extras[i].Id);
            }

            extraMemberCount++;
        }
    }

    // ------------------------------------------------------------------
    // 6. Tasks with chain-consistent statuses.
    //
    // Each project's tasks form a chain: task[i] depends on task[i+1].
    // Therefore task[i+1] must be "done" before task[i] can advance.
    // For each chain we pick a chainProgress in [0..n]:
    //   chainProgress == 0  -> only leaf task is in_progress/in_review
    //   chainProgress == n  -> whole chain is done
    // Statuses within a chain are then determined deterministically:
    //   task[n-1 .. n-p]   -> done
    //   task[n-p-1]        -> activeKey (in_progress or in_review)
    //   task[0 .. n-p-2]   -> backlog
    // ------------------------------------------------------------------
    Console.WriteLine($"Creating {recordCount} tasks...");
    var taskIds = new List<int>();
    var taskProjectIds = new Dictionary<int, int>();
    var tasksByProject = new Dictionary<int, List<int>>();
    var statusUsage = new Dictionary<string, int>
    {
        ["backlog"] = 0,
        ["in_progress"] = 0,
        ["in_review"] = 0,
        ["done"] = 0,
    };

    var taskProjectCount = Math.Max(
        1,
        Math.Min(projects.Count, recordCount / 6));
    var taskProjects = projects
        .OrderBy(_ => faker.Random.Guid())
        .Take(taskProjectCount)
        .ToList();

    var tasksPerProject = recordCount / taskProjects.Count;
    var extraTasks = recordCount % taskProjects.Count;

    for (var projectIndex = 0; projectIndex < taskProjects.Count; projectIndex++)
    {
        var project = taskProjects[projectIndex];
        var managerToken = accessTokens[project.ManagerId];
        var projectSpan = project.Deadline - project.StartTime;

        var projectTaskIds = new List<int>();
        tasksByProject[project.Id] = projectTaskIds;

        var n = tasksPerProject + (projectIndex < extraTasks ? 1 : 0);

        var chainProgress = faker.Random.Int(0, n);
        var activeKey = faker.Random.Bool() ? "in_progress" : "in_review";

        var statusKeys = new string[n];
        for (var i = 0; i < n; i++)
        {
            if (i >= n - chainProgress) statusKeys[i] = "done";
            else if (i == n - chainProgress - 1) statusKeys[i] = activeKey;
            else statusKeys[i] = "backlog";
        }

        for (var taskIndex = 0; taskIndex < n; taskIndex++)
        {
            var statusKey = statusKeys[taskIndex];
            var assigneeId = faker.PickRandom(projectAssigneeIds[project.Id]);

            // Task deadline stays inside the project window.
            var taskDeadline = project.StartTime
                + projectSpan * faker.Random.Double(0.1, 0.9);

            var created = await api.PostAsync<EntityId>("/task", new CreateTaskDto(
                ProjectId: project.Id,
                Name: Truncate(faker.Commerce.ProductName(), 64),
                Description: Truncate(faker.Lorem.Sentences(2), 1024),
                Deadline: taskDeadline,
                StatusId: statusIds[statusKey],
                AssigneeId: assigneeId,
                EstimatedTime: faker.Random.Int(30, 600)),
                authToken: managerToken);

            var taskId = created.RequireId();
            taskIds.Add(taskId);
            taskProjectIds[taskId] = project.Id;
            projectTaskIds.Add(taskId);
            statusUsage[statusKey]++;
        }
    }

    // ------------------------------------------------------------------
    // 7. Task <-> Category associations (2-3 unique categories per task).
    // ------------------------------------------------------------------
    Console.WriteLine("Associating tasks with categories...");
    var projectManagerTokens = projects
        .ToDictionary(p => p.Id, p => accessTokens[p.ManagerId]);

    var taskCategoryCount = 0;
    foreach (var taskId in taskIds)
    {
        var selectedCategories = categoryIds
            .OrderBy(_ => faker.Random.Guid())
            .Take(faker.Random.Int(2, 3))
            .ToArray();

        var managerToken = projectManagerTokens[taskProjectIds[taskId]];
        await api.PostEmptyAsync(
            $"/task/{taskId}/categories/add",
            selectedCategories,
            authToken: managerToken);

        taskCategoryCount += selectedCategories.Length;
    }

    // ------------------------------------------------------------------
    // 8. Task dependencies: chain plus one extra edge (acyclic).
    // ------------------------------------------------------------------
    Console.WriteLine("Creating task dependencies...");
    var dependencyCount = 0;
    foreach (var project in taskProjects)
    {
        var managerToken = accessTokens[project.ManagerId];
        var projectTaskIds = tasksByProject[project.Id];

        for (var i = 0; i + 1 < projectTaskIds.Count; i++)
        {
            try
            {
                await api.PostEmptyAsync(
                    $"/task/{projectTaskIds[i]}/dep/{projectTaskIds[i + 1]}",
                    authToken: managerToken);
            }
            catch (Exception e)
            {
                Console.WriteLine($"failed to add task: {e.Message}");
            }
            dependencyCount++;
        }

        if (projectTaskIds.Count >= 3)
        {
            try
            {
                await api.PostEmptyAsync(
                    $"/task/{projectTaskIds[0]}/dep/{projectTaskIds[2]}",
                    authToken: managerToken);
            }
            catch (Exception e)
            {
                Console.WriteLine($"failed to add task: {e.Message}");
            }
            dependencyCount++;
        }
    }

    // ------------------------------------------------------------------
    // 9. Discussion posts, some replies, created by the post author.
    // ------------------------------------------------------------------
    Console.WriteLine($"Creating {recordCount} discussion posts...");
    var postIds = new List<int>();
    var postsByTask = new Dictionary<int, List<int>>();

    for (var i = 0; i < recordCount; i++)
    {
        var taskId = faker.PickRandom(taskIds);
        var projectId = taskProjectIds[taskId];

        if (!postsByTask.TryGetValue(taskId, out var taskPosts))
        {
            taskPosts = [];
            postsByTask[taskId] = taskPosts;
        }

        int? parentId = null;
        if (taskPosts.Count > 0 && faker.Random.Int(0, 99) < 35)
        {
            parentId = faker.PickRandom(taskPosts);
        }

        var authorId = faker.PickRandom(projectMemberIds[projectId]);

        var created = await api.PostAsync<EntityId>("/discussion", new CreateDiscussionDto(
            TaskId: taskId,
            AuthorId: authorId,
            Title: Truncate(faker.Lorem.Sentence(4), 48),
            Body: Truncate(faker.Lorem.Sentences(2), 512),
            ParentId: parentId),
            authToken: accessTokens[authorId]);

        var postId = created.RequireId();
        postIds.Add(postId);
        taskPosts.Add(postId);
    }

    Console.WriteLine();
    Console.WriteLine("Database populated:");
    Console.WriteLine($"  users:               {users.Count}");
    Console.WriteLine($"  sessions:            {accessTokens.Count}");
    Console.WriteLine($"  categories:          {categoryIds.Count}");
    Console.WriteLine($"  statuses:            {statusIds.Count}");
    Console.WriteLine($"  projects:            {projects.Count}");
    Console.WriteLine($"  project_members:     {projects.Count + extraMemberCount}");
    Console.WriteLine($"  tasks:               {taskIds.Count}");
    Console.WriteLine($"    backlog:           {statusUsage["backlog"]}");
    Console.WriteLine($"    in_progress:       {statusUsage["in_progress"]}");
    Console.WriteLine($"    in_review:         {statusUsage["in_review"]}");
    Console.WriteLine($"    done:              {statusUsage["done"]}");
    Console.WriteLine($"  task_categories:     {taskCategoryCount}");
    Console.WriteLine($"  tasks_dependencies:  {dependencyCount}");
    Console.WriteLine($"  discussion_posts:    {postIds.Count}");
    Console.WriteLine();
    Console.WriteLine("Skipped (no HTTP API): roles, permissions, role_permissions,");
    Console.WriteLine("                       user_roles, audit_log.");

    return 0;
}
catch (Exception ex)
{
    Console.Error.WriteLine();
    Console.Error.WriteLine($"Population failed: {ex.Message}");
    return 1;
}

static void PrintUsage()
{
    Console.WriteLine("""
        Usage: dotnet run populate.cs -- [options]

        Options:
          --base-url <url>  Base URL of the API (default: http://localhost:6200)
          --count <n>       Number of tasks and discussion posts (default: 60)
          --no-reset        Do not call POST /db_reset before seeding
          -h, --help        Show this help

        Fixed seed sizes:
          users      = 20
          projects   = 15
          categories = 25
          statuses   = 4 (backlog, in progress, in review, done)
        """);
}

static string CreateUsername(
    Faker faker,
    string firstName,
    int index,
    HashSet<string> usedUsernames)
{
    var baseName = AsciiAlphanumeric(firstName).ToLowerInvariant();
    while (baseName.Length < 2)
    {
        baseName = AsciiAlphanumeric(firstName).ToLowerInvariant();
    }

    if (baseName.Length > 20)
    {
        baseName = baseName[..20];
    }

    var candidate = $"{baseName}{index}";
    while (!usedUsernames.Add(candidate))
    {
        candidate = $"{baseName}{index}{faker.Random.AlphaNumeric(4).ToLowerInvariant()}";
    }

    return candidate;
}

static string AsciiAlphanumeric(string value)
{
    return new string(value
        .Where(c =>
            (c >= 'a' && c <= 'z') ||
            (c >= 'A' && c <= 'Z') ||
            (c >= '0' && c <= '9'))
        .ToArray());
}

static string Truncate(string value, int maxLength)
{
    if (value.Length <= maxLength)
    {
        return value;
    }

    return value[..maxLength].TrimEnd();
}

// ---------------------------------------------------------------------------
// Minimal HTTP client for the OpenAPI operations used by this script.
// ---------------------------------------------------------------------------
public sealed class ApiClient : IDisposable
{
    private static readonly JsonSerializerOptions JsonOptions = CreateJsonOptions();

    private readonly HttpClient _http = new()
    {
        Timeout = TimeSpan.FromSeconds(120),
    };

    private readonly Uri _baseUri;

    public ApiClient(string baseUrl)
    {
        _baseUri = new Uri(baseUrl.TrimEnd('/') + "/", UriKind.Absolute);
    }

    public async Task<T> GetAsync<T>(string path, string? authToken = null)
    {
        using var response = await SendAsync(HttpMethod.Get, path, body: null, authToken);
        return await ReadAsync<T>(response, $"GET {path}");
    }

    public async Task<T> PostAsync<T>(string path, object body, string? authToken = null)
    {
        using var response = await SendAsync(HttpMethod.Post, path, body, authToken);
        return await ReadAsync<T>(response, $"POST {path}");
    }

    public async Task PostEmptyAsync(string path, object? body = null, string? authToken = null)
    {
        using var response = await SendAsync(HttpMethod.Post, path, body, authToken);
    }

    public void Dispose() => _http.Dispose();

    private async Task<HttpResponseMessage> SendAsync(
        HttpMethod method,
        string path,
        object? body,
        string? authToken)
    {
        using var request = new HttpRequestMessage(
            method,
            new Uri(_baseUri, path.TrimStart('/')));

        if (!string.IsNullOrEmpty(authToken))
        {
            request.Headers.Authorization = new AuthenticationHeaderValue("Bearer", authToken);
        }

        if (body is not null)
        {
            var json = JsonSerializer.Serialize(body, body.GetType(), JsonOptions);
            request.Content = new StringContent(json, Encoding.UTF8, "application/json");
        }

        var response = await _http.SendAsync(request);
        if (response.IsSuccessStatusCode)
        {
            return response;
        }

        var status = response.StatusCode;
        var reason = response.ReasonPhrase;
        var details = await response.Content.ReadAsStringAsync();
        response.Dispose();

        throw new HttpRequestException(
            $"{method} {path} -> {(int)status} {reason}: {DescribeError(details)}");
    }

    private static async Task<T> ReadAsync<T>(
        HttpResponseMessage response,
        string operation)
    {
        var json = await response.Content.ReadAsStringAsync();
        if (string.IsNullOrWhiteSpace(json))
        {
            throw new InvalidOperationException(
                $"{operation} returned an empty response.");
        }

        return JsonSerializer.Deserialize<T>(json, JsonOptions)
            ?? throw new InvalidOperationException(
                $"{operation} returned an invalid JSON response.");
    }

    private static string DescribeError(string body)
    {
        if (string.IsNullOrWhiteSpace(body))
        {
            return "(empty response body)";
        }

        try
        {
            var error = JsonSerializer.Deserialize<ApiError>(body, JsonOptions);
            if (error is not null)
            {
                return $"{error.Details} (HTTP {error.Code})";
            }
        }
        catch (JsonException)
        {
            // Not an HttpError payload; fall through and show the raw body.
        }

        return body;
    }

    private static JsonSerializerOptions CreateJsonOptions()
    {
        var options = new JsonSerializerOptions(JsonSerializerDefaults.Web)
        {
            PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
            DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull,
        };

        options.Converters.Add(
            new JsonStringEnumConverter<ProjectRole>(JsonNamingPolicy.SnakeCaseLower));

        return options;
    }
}

// ---------------------------------------------------------------------------
// Request models.
// ---------------------------------------------------------------------------
public sealed record SignupDto(
    string Email,
    string Username,
    string Password,
    string FirstName,
    string SecondName,
    string? Bio = null);

public sealed record SigninDto(
    string Identity,
    string Password);

public sealed record CreateCategoryDto(
    string Name,
    int BadgeColor,
    int Urgency);

public sealed record CreateStatusDto(
    string Name,
    int Color,
    bool Ready,
    bool Pending);

public sealed record CreateProjectDto(
    int ManagerId,
    string Name,
    string Description,
    DateTime StartTime,
    DateTime Deadline);

public sealed record AddMemberDto(
    int MemberId,
    ProjectRole Role);

public sealed record CreateTaskDto(
    int ProjectId,
    string Name,
    string? Description,
    DateTime Deadline,
    int StatusId,
    int AssigneeId,
    int EstimatedTime);

public sealed record CreateDiscussionDto(
    int TaskId,
    int AuthorId,
    string Title,
    string Body,
    int? ParentId = null);

public enum ProjectRole
{
    Observer,
    Manager,
    Worker,
}

// ---------------------------------------------------------------------------
// Minimal response models.
// ---------------------------------------------------------------------------
public sealed record HealthResponse(string Status);

public sealed record SessionResponse(string AccessToken);

public sealed record EntityId(int? Id)
{
    public int RequireId() =>
        Id ?? throw new InvalidOperationException(
            "The API returned an entity without an id.");
}

public sealed record ApiError(int Code, string Details);

// ---------------------------------------------------------------------------
// Seed bookkeeping types (never serialized).
// ---------------------------------------------------------------------------
public sealed record UserSeed(int Id, string Username);

public sealed record ProjectSeed(int Id, int ManagerId, DateTime StartTime, DateTime Deadline);