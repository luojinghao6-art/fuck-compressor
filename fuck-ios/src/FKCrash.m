// ucontext_t (faulting PC/LR/SP) is only exposed by the SDK header when _XOPEN_SOURCE is set.
#define _XOPEN_SOURCE 700
#import "FKCrash.h"
#import <execinfo.h>
#import <signal.h>
#import <unistd.h>
#import <fcntl.h>
#import <string.h>
#import <stdio.h>
#import <stdlib.h>
#import <ucontext.h>

// On-device crash journal.
//
// * Location: Library/Application Support/FuckCompress/fk_last_crash.txt — NOT Documents, which
//   is visible to the Files app / desktop when UIFileSharingEnabled is on (stack addresses and
//   paths should stay inside the sandbox). The root view controller shows the report on the
//   next launch with a "复制" button so the user can paste it back to the developer.
// * Append-only: an uncaught NSException is written by fk_uncaught_exception, then libobjc calls
//   abort() -> SIGABRT -> fk_signal_handler. The handler MUST open with O_APPEND, otherwise it
//   truncates the exception name/reason/stack that was just written.
// * A Rust panic (panic = "abort" in release) is appended by the panic hook installed through
//   fuck_set_panic_log_path() before the process aborts.
// * Signals run on a dedicated alternate stack (sigaltstack + SA_ONSTACK) so stack-overflow
//   crashes can still be journaled, and the faulting PC/LR/SP are recorded from ucontext.

extern void fuck_set_panic_log_path(const char *path);

static char g_crash_path[1024];
static volatile sig_atomic_t g_exception_written = 0;
static unsigned char g_alt_stack[64 * 1024];

static NSString *fk_crash_dir(void) {
    NSArray<NSString *> *dirs = NSSearchPathForDirectoriesInDomains(NSApplicationSupportDirectory, NSUserDomainMask, YES);
    NSString *dir = dirs.firstObject;
    if (dir.length == 0) return nil;
    return [dir stringByAppendingPathComponent:@"FuckCompress"];
}

static NSString *fk_crash_path_ns(void) {
    NSString *dir = fk_crash_dir();
    if (dir.length == 0) return nil;
    return [dir stringByAppendingPathComponent:@"fk_last_crash.txt"];
}

static void fk_uncaught_exception(NSException *ex) {
    @try {
        NSString *path = fk_crash_path_ns();
        if (path.length == 0) return;
        NSMutableString *m = [NSMutableString string];
        [m appendFormat:@"ObjC exception\nname: %@\nreason: %@\n", ex.name, ex.reason];
        [m appendString:@"-- exception stack --\n"];
        for (NSString *line in ex.callStackSymbols) [m appendFormat:@"%@\n", line];
        [m appendFormat:@"\n-- thread stack --\n"];
        for (NSString *line in [NSThread callStackSymbols]) [m appendFormat:@"%@\n", line];
        [m appendString:@"\n"];
        // Append to whatever is already there (e.g. a Rust panic line) without truncating it.
        NSMutableData *data = [NSMutableData data];
        NSData *old = [NSData dataWithContentsOfFile:path];
        if (old.length > 0) [data appendData:old];
        NSData *mine = [m dataUsingEncoding:NSUTF8StringEncoding];
        if (mine) [data appendData:mine];
        [data writeToFile:path atomically:YES];
        g_exception_written = 1;
    } @catch (NSException *ignored) {
    }
}

static void fk_signal_handler(int sig, siginfo_t *info, void *uctx) {
    if (g_crash_path[0]) {
        int fd = open(g_crash_path, O_WRONLY | O_CREAT | O_APPEND, 0644);
        if (fd >= 0) {
            char buf[256];
            int n = snprintf(buf, sizeof(buf), "%sSIGNAL %d (si_code=%d si_addr=%p)\n",
                             g_exception_written ? "\n-- signal after exception --\n" : "",
                             sig, info ? (int)info->si_code : 0, info ? info->si_addr : NULL);
            if (n > 0) (void)!write(fd, buf, (size_t)n);
#if defined(__arm64__)
            if (uctx) {
                const ucontext_t *uc = (const ucontext_t *)uctx;
                uintptr_t pc = (uintptr_t)uc->uc_mcontext->__ss.__pc;
                uintptr_t lr = (uintptr_t)uc->uc_mcontext->__ss.__lr;
                uintptr_t fp = (uintptr_t)uc->uc_mcontext->__ss.__fp;
                uintptr_t sp = (uintptr_t)uc->uc_mcontext->__ss.__sp;
                n = snprintf(buf, sizeof(buf), "  pc=%p lr=%p fp=%p sp=%p\n",
                             (void *)pc, (void *)lr, (void *)fp, (void *)sp);
                if (n > 0) (void)!write(fd, buf, (size_t)n);
            }
#endif
            void *frames[64];
            int cnt = backtrace(frames, 64);
            if (cnt > 0) backtrace_symbols_fd(frames, cnt, fd);
            close(fd);
        }
    }
    // Restore the default action and re-raise so the system still terminates the process.
    signal(sig, SIG_DFL);
    raise(sig);
}

void FKCrashInstallHandlers(void) {
    @try {
        NSString *path = fk_crash_path_ns();
        if (path.length > 0) {
            [[NSFileManager defaultManager] createDirectoryAtPath:[path stringByDeletingLastPathComponent]
                                      withIntermediateDirectories:YES attributes:nil error:NULL];
            const char *u = path.UTF8String;
            if (u && strlen(u) < sizeof(g_crash_path)) {
                strcpy(g_crash_path, u);
                fuck_set_panic_log_path(g_crash_path);
            }
        }
        NSSetUncaughtExceptionHandler(&fk_uncaught_exception);
        stack_t ss;
        memset(&ss, 0, sizeof(ss));
        ss.ss_sp = g_alt_stack;
        ss.ss_size = sizeof(g_alt_stack);
        ss.ss_flags = 0;
        sigaltstack(&ss, NULL);
        struct sigaction sa;
        memset(&sa, 0, sizeof(sa));
        sa.sa_sigaction = fk_signal_handler;
        sa.sa_flags = SA_SIGINFO | SA_ONSTACK;
        sigemptyset(&sa.sa_mask);
        sigaction(SIGABRT, &sa, NULL);
        sigaction(SIGSEGV, &sa, NULL);
        sigaction(SIGBUS, &sa, NULL);
        sigaction(SIGILL, &sa, NULL);
        sigaction(SIGFPE, &sa, NULL);
        sigaction(SIGTRAP, &sa, NULL);
    } @catch (NSException *ignored) {
    }
}

NSString *FKCrashReadAndClear(void) {
    NSString *path = fk_crash_path_ns();
    if (path.length == 0) return nil;
    NSData *data = [NSData dataWithContentsOfFile:path];
    if (data.length == 0) return nil;
    NSString *s = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
    if (!s) s = [[NSString alloc] initWithData:data encoding:NSISOLatin1StringEncoding];
    // Only delete once the report was actually decoded, so a read hiccup never loses it.
    if (s) [[NSFileManager defaultManager] removeItemAtPath:path error:NULL];
    return s;
}
