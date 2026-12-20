// Thin Objective-C wrapper around the fuck-core C ABI (crates/fuck-ios) plus shared
// formatting / preview helpers. Every function here is synchronous: call from a
// background queue.
#import <Foundation/Foundation.h>
#import <UIKit/UIKit.h>

NS_ASSUME_NONNULL_BEGIN

typedef void (^FKProgressBlock)(uint64_t done, uint64_t total);
/// Progress block that can cancel the operation by returning NO.
typedef BOOL (^FKProgressCancelBlock)(uint64_t done, uint64_t total);

/// Core version string ("0.4.0").
NSString *FKVersion(void);

/// Open an archive into the global session. Returns {"format":..,"items":[{path,dir,size,mtime,comp,method}]}.
NSDictionary<NSString *, id> * _Nullable FKOpen(NSString *path, NSString *password, NSError * _Nullable * _Nullable error);

/// Close the session (frees cached decoded segments).
void FKClose(void);

/// Drop cached decoded segments of the open session (call on a memory warning).
void FKDropCaches(void);

/// Read up to maxBytes of an entry's original bytes. Empty files return empty data,
/// missing entries return nil + error.
NSData * _Nullable FKPreview(NSString *entry, int64_t maxBytes, NSError * _Nullable * _Nullable error);

/// Like FKPreview, with progress + cancellation (`cancel` returns NO to stop; error is "cancelled").
NSData * _Nullable FKPreviewCb(NSString *entry, int64_t maxBytes, FKProgressCancelBlock _Nullable cancel,
                               NSError * _Nullable * _Nullable error);

/// Compress local input paths into out. Returns {"raw":N,"out":N,"files":N,"elapsed_ms":N,"codec":..,"encrypted":bool}.
NSDictionary<NSString *, id> * _Nullable FKCompress(NSArray<NSString *> *inputs, NSString *out, NSString *format,
                                                    NSString *strategy, NSString *password,
                                                    FKProgressBlock _Nullable progress,
                                                    NSError * _Nullable * _Nullable error);

/// Extract with progress; >= 0 = files, -1 = cancelled, -2 = error.
int64_t FKExtract(NSString *archive, NSString *outDir, NSString *password,
                  FKProgressBlock _Nullable progress, NSError * _Nullable * _Nullable error);

/// Thread-safe cancel request for the running FKExtract / FKPreviewCb.
void FKCancelExtract(void);
/// Clear the cancel flag; call on the main thread right before starting a cancellable task
/// (FKExtract no longer resets it on entry, so an early cancel is not lost).
void FKResetCancel(void);

// ---- shared helpers ----

/// "512 B" / "1.5 KB" / "2.34 MB" / "1.00 GB".
NSString *FKHuman(uint64_t n);
/// Map common English core errors to Chinese; unknown text is returned unchanged.
NSString *FKFriendlyError(NSString *raw);
NSString *FKHexDump(NSData *d, NSUInteger maxBytes);
NSString *FKDecodeText(NSData *d);
BOOL FKLooksLikeImage(NSData *d);
BOOL FKIsLikelyBinary(NSData *d);
/// Decode an image safely: reject > 16M pixels, downsample to <= 2048 px, return nil + reason.
/// `outOrigW` / `outOrigH` (optional) receive the original pixel dimensions.
UIImage * _Nullable FKDecodeImage(NSData *data, NSString * _Nullable * _Nullable errorText,
                                  long long * _Nullable outOrigW, long long * _Nullable outOrigH);
/// Insert line breaks into pathologically long single lines so UITextView can lay the text out.
NSString *FKWrapLongLines(NSString *text, NSUInteger maxCol);
/// Strip path-hostile characters from a display name.
NSString *FKSanitize(NSString *name);

NS_ASSUME_NONNULL_END
