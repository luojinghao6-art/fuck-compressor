// Minimal on-device crash journal: Objective-C exceptions, fatal signals and Rust panics are
// appended to <Application Support>/FuckCompress/fk_last_crash.txt so a sideloaded (no Xcode)
// build can report why it died. The root view controller shows the report on the next launch
// (with a copy button) and deletes the file.
#import <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN
/// Install the NSException + signal handlers and the Rust panic hook. Call once at main() start.
void FKCrashInstallHandlers(void);
/// Returns the last crash report (and deletes the file), or nil when there is none.
NSString * _Nullable FKCrashReadAndClear(void);
NS_ASSUME_NONNULL_END
