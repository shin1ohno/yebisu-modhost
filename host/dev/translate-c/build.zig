//! Development-only stand-in: this container cannot reach codeberg.org. It offers the part of
//! translate-c's `Translator` that ghostty's wrapper uses, on Zig's own TranslateC step.
const std = @import("std");
pub const Translator = struct {
    pub const LinkSystemLib = struct { name: []const u8, options: std.Build.Module.LinkSystemLibraryOptions = .{} };
    pub const Options = struct {
        c_source_file: std.Build.LazyPath,
        target: std.Build.ResolvedTarget,
        optimize: std.builtin.OptimizeMode,
        link_libc: bool = true,
        link_system_libs: []const LinkSystemLib = &.{},
        default_init: ?bool = null,
        libc_file: ?std.Build.LazyPath = null,
        extra_args: []const []const u8 = &.{},
    };
    step: *std.Build.Step.TranslateC,
    mod: *std.Build.Module,
    pub fn init(dep: *std.Build.Dependency, o: Options) Translator {
        const s = dep.builder.addTranslateC(.{ .root_source_file = o.c_source_file, .target = o.target, .optimize = o.optimize, .link_libc = o.link_libc });
        for (o.link_system_libs) |l| s.linkSystemLibrary(l.name, .{ .preferred_link_mode = l.options.preferred_link_mode, .search_strategy = l.options.search_strategy });
        return .{ .step = s, .mod = s.createModule() };
    }
    pub fn linkLibrary(t: Translator, lib: *std.Build.Step.Compile) void { t.step.addIncludePath(lib.getEmittedIncludeTree()); t.mod.linkLibrary(lib); }
    pub fn addIncludePath(t: Translator, p: std.Build.LazyPath) void { t.step.addIncludePath(p); }
    pub fn addSystemIncludePath(t: Translator, p: std.Build.LazyPath) void { t.step.addSystemIncludePath(p); }
};
pub fn build(b: *std.Build) void { _ = b; }
