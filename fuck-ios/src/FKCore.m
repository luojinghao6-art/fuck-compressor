#import "FKCore.h"
#import <ImageIO/ImageIO.h>
#import <CoreGraphics/CoreGraphics.h>
#include <stdint.h>
#include <stddef.h>
#include <string.h>
#include <stdlib.h>

// ---- C ABI exported by crates/fuck-ios (see crates/fuck-ios/src/lib.rs) ----
typedef void (*FuckProgressFn)(uint64_t, uint64_t, void *);
typedef int32_t (*FuckProgressBoolFn)(uint64_t, uint64_t, void *);
extern const char *fuck_version(void);
extern void fuck_free_string(char *p);
extern void fuck_free_bytes(uint8_t *p, size_t len);
extern char *fuck_open(const char *path, const char *password, char *err, size_t err_cap);
extern void fuck_close(void);
extern void fuck_drop_caches(void);
extern uint8_t *fuck_preview(const char *entry, int64_t max_bytes, size_t *out_len, char *err, size_t err_cap);
extern uint8_t *fuck_preview_cb(const char *entry, int64_t max_bytes, FuckProgressBoolFn cb, void *ctx,
                                size_t *out_len, char *err, size_t err_cap);
extern char *fuck_compress(const char **inputs, size_t n_inputs, const char *out, const char *format,
                           const char *strategy, int32_t level, const char *password,
                           FuckProgressFn cb, void *ctx, char *err, size_t err_cap);
extern void fuck_cancel_extract(void);
extern void fuck_reset_cancel(void);
extern int64_t fuck_extract(const char *archive, const char *outdir, const char *password,
                            FuckProgressFn cb, void *ctx, char *err, size_t err_cap);

static NSError *fk_err(NSString *msg) {
    return [NSError errorWithDomain:@"FuckCore" code:1 userInfo:@{NSLocalizedDescriptionKey: msg ?: @"未知错误"}];
}

static NSString *fk_err_str(const char *buf) {
    if (!buf || !buf[0]) return @"未知错误";
    NSString *s = [NSString stringWithUTF8String:buf];
    return s.length ? s : @"未知错误";
}

NSString *FKVersion(void) {
    const char *v = fuck_version();
    return v ? [NSString stringWithUTF8String:v] : @"?";
}

// Progress trampolines: the C callbacks run on whatever thread core calls them from (Rust
// threads without an autorelease pool), so every callback is wrapped in its own pool.
@interface FKProgressCtx : NSObject
@property (nonatomic, copy) FKProgressBlock block;
@property (nonatomic, copy) FKProgressCancelBlock cancelBlock;
@end
@implementation FKProgressCtx
@end

static void fk_progress_cb(uint64_t done, uint64_t total, void *ctx) {
    @autoreleasepool {
        FKProgressCtx *c = (__bridge FKProgressCtx *)ctx;
        if (c.block) c.block(done, total);
    }
}

static int32_t fk_preview_progress_cb(uint64_t done, uint64_t total, void *ctx) {
    @autoreleasepool {
        FKProgressCtx *c = (__bridge FKProgressCtx *)ctx;
        return (c.cancelBlock && !c.cancelBlock(done, total)) ? 0 : 1;
    }
}

NSDictionary<NSString *, id> * _Nullable FKOpen(NSString *path, NSString *password, NSError **error) {
    char err[1024] = {0};
    char *json = fuck_open(path.UTF8String ?: "", (password ?: @"").UTF8String, err, sizeof(err));
    if (!json) {
        if (error) *error = fk_err(fk_err_str(err));
        return nil;
    }
    NSData *d = [NSData dataWithBytes:json length:strlen(json)];
    fuck_free_string(json);
    NSError *je = nil;
    id obj = [NSJSONSerialization JSONObjectWithData:d options:0 error:&je];
    if (![obj isKindOfClass:[NSDictionary class]]) {
        if (error) *error = fk_err(@"解析结果失败");
        return nil;
    }
    return obj;
}

void FKClose(void) { fuck_close(); }
void FKDropCaches(void) { fuck_drop_caches(); }

NSData * _Nullable FKPreview(NSString *entry, int64_t maxBytes, NSError **error) {
    char err[1024] = {0};
    size_t len = 0;
    uint8_t *p = fuck_preview(entry.UTF8String ?: "", maxBytes, &len, err, sizeof(err));
    if (!p) {
        if (err[0]) {
            if (error) *error = fk_err(fk_err_str(err));
            return nil;
        }
        return [NSData data]; // empty entry / nothing to read, no error
    }
    NSData *d = [NSData dataWithBytes:p length:len];
    fuck_free_bytes(p, len);
    return d;
}

NSData * _Nullable FKPreviewCb(NSString *entry, int64_t maxBytes, FKProgressCancelBlock cancel, NSError **error) {
    char err[1024] = {0};
    size_t len = 0;
    FKProgressCtx *pc = nil;
    FuckProgressBoolFn cb = NULL;
    void *ctx = NULL;
    if (cancel) {
        pc = [FKProgressCtx new];
        pc.cancelBlock = cancel;
        cb = fk_preview_progress_cb;
        ctx = (__bridge void *)pc;
    }
    uint8_t *p = fuck_preview_cb(entry.UTF8String ?: "", maxBytes, cb, ctx, &len, err, sizeof(err));
    if (!p) {
        if (err[0]) {
            if (error) *error = fk_err(fk_err_str(err));
            return nil;
        }
        return [NSData data];
    }
    NSData *d = [NSData dataWithBytes:p length:len];
    fuck_free_bytes(p, len);
    return d;
}

NSDictionary<NSString *, id> * _Nullable FKCompress(NSArray<NSString *> *inputs, NSString *out, NSString *format,
                                                    NSString *strategy, NSString *password,
                                                    FKProgressBlock progress, NSError **error) {
    size_t n = inputs.count;
    const char **argv = (const char **)calloc(n ? n : 1, sizeof(char *));
    if (!argv) {
        if (error) *error = fk_err(@"内存不足");
        return nil;
    }
    for (size_t i = 0; i < n; i++) argv[i] = inputs[i].UTF8String;

    FKProgressCtx *pc = nil;
    FuckProgressFn cb = NULL;
    void *ctx = NULL;
    if (progress) {
        pc = [FKProgressCtx new];
        pc.block = progress;
        cb = fk_progress_cb;
        ctx = (__bridge void *)pc;
    }
    char err[1024] = {0};
    char *json = fuck_compress(argv, n, out.UTF8String, format.UTF8String, strategy.UTF8String, 0,
                               (password ?: @"").UTF8String, cb, ctx, err, sizeof(err));
    free(argv);
    if (!json) {
        if (error) *error = fk_err(fk_err_str(err));
        return nil;
    }
    NSData *d = [NSData dataWithBytes:json length:strlen(json)];
    fuck_free_string(json);
    NSError *je = nil;
    id obj = [NSJSONSerialization JSONObjectWithData:d options:0 error:&je];
    if (![obj isKindOfClass:[NSDictionary class]]) {
        if (error) *error = fk_err(@"解析结果失败");
        return nil;
    }
    return obj;
}

int64_t FKExtract(NSString *archive, NSString *outDir, NSString *password, FKProgressBlock progress, NSError **error) {
    FKProgressCtx *pc = nil;
    FuckProgressFn cb = NULL;
    void *ctx = NULL;
    if (progress) {
        pc = [FKProgressCtx new];
        pc.block = progress;
        cb = fk_progress_cb;
        ctx = (__bridge void *)pc;
    }
    char err[1024] = {0};
    int64_t n = fuck_extract(archive.UTF8String, outDir.UTF8String, (password ?: @"").UTF8String, cb, ctx, err, sizeof(err));
    if (n == -2) {
        if (error) *error = fk_err(fk_err_str(err));
    }
    return n;
}

void FKCancelExtract(void) { fuck_cancel_extract(); }
void FKResetCancel(void) { fuck_reset_cancel(); }

// ---- helpers ----

NSString *FKHuman(uint64_t n) {
    if (n < 1024) return [NSString stringWithFormat:@"%llu B", (unsigned long long)n];
    if (n < 1024ULL * 1024ULL) return [NSString stringWithFormat:@"%.1f KB", (double)n / 1024.0];
    if (n < 1024ULL * 1024ULL * 1024ULL) return [NSString stringWithFormat:@"%.2f MB", (double)n / (1024.0 * 1024.0)];
    return [NSString stringWithFormat:@"%.2f GB", (double)n / (1024.0 * 1024.0 * 1024.0)];
}

NSString *FKFriendlyError(NSString *raw) {
    if (raw.length == 0) return @"未知错误";
    NSString *l = raw.lowercaseString ?: @"";
    BOOL (^has)(NSString *) = ^BOOL(NSString *k) { return [l rangeOfString:k].location != NSNotFound; };
    // password / crypto
    if (has(@"decrypt failed")) return @"解密失败：密码错误或压缩包已损坏";
    if (has(@"wrong password")) return @"密码错误";
    if ([l rangeOfString:@"password"].location != NSNotFound && has(@"required")) return @"需要输入密码";
    if (has(@"kdf") || has(@"unsupported cipher")) return @"压缩包头部损坏，或使用了不支持的加密参数";
    if (has(@"unsupported version")) return @"不支持的存档版本（旧版本存档请用对应版本打开，或重新压缩）";
    if (has(@"密码只支持")) return raw;
    // format / structure
    if (has(@"unrecognized archive format") || has(@"unknown format")) return @"不是支持的压缩包格式（支持 .fuck / .zip / .tar / .tar.gz）";
    if (has(@"unsupported") && (has(@"format") || has(@"magic"))) return @"不是支持的压缩包格式";
    if (has(@"entry is encrypted") || has(@"is encrypted (unsupported")) return @"不支持加密的 zip 压缩包（请先用密码解压出明文再处理）";
    if (has(@"unsupported compression method")) return @"不支持的 zip 压缩方式（可能已损坏，或使用了 v1 未支持的算法）";
    if (has(@"multi-disk")) return @"不支持分卷压缩包";
    if (has(@"zip64")) return @"不支持 zip64 压缩包（或压缩包已损坏）";
    if (has(@"end of central directory not found") || has(@"bad central directory") ||
        has(@"central directory out of range") || has(@"central directory size mismatch") ||
        has(@"local header") || has(@"zip: file too small") || has(@"zip: entry") && has(@"truncated")) {
        return @"压缩包已损坏（不是有效的 zip 文件，或文件不完整）";
    }
    if (has(@"bad magic") || has(@"too small for header") || has(@"truncated") || has(@"too short") ||
        has(@"tar: header checksum") || has(@"tar: bad") || has(@"tar: not a ustar") || has(@"gzip: bad magic") ||
        has(@"gzip: truncated")) {
        return @"压缩包不完整或已损坏";
    }
    if (has(@"header checksum") || has(@"integrity check") || has(@"crc mismatch") || has(@"sha256 mismatch") ||
        has(@"corrupted") || has(@"size mismatch")) {
        return @"数据校验失败：压缩包已损坏";
    }
    if (has(@"budget exceeded") || has(@"exceeds the limit")) return @"压缩包展开后体积异常过大，已拒绝（可能是压缩炸弹）";
    if (has(@"unsafe archive path") || has(@"refusing to extract") || has(@"path traversal") || has(@"empty archive path")) return @"压缩包内含有不安全的路径，已拒绝解压";
    if (has(@"case-insensitive name collision")) return @"压缩包内有仅大小写不同的同名文件，在当前系统上会互相覆盖，已拒绝解压";
    // filesystem
    if (has(@"entry not found") || has(@"no such file") || has(@"os error 2")) return @"找不到文件或条目";
    if (has(@"cannot open") || has(@"cannot read") || has(@"permission denied") || has(@"os error 13")) return @"无法读取文件（没有权限或文件已被移走）";
    if (has(@"no space") || has(@"enospc") || has(@"disk full") || has(@"os error 28") || has(@"out of disk") || has(@"not enough free")) return @"存储空间不足";
    if (has(@"cannot create") || has(@"cannot write")) return @"无法写入文件（存储空间不足或目录不可写）";
    if (has(@"out of range") || has(@"offset overflow") || has(@"length overflow") || has(@"raw length mismatch") || has(@"bad octal") || has(@"segment")) return @"压缩包结构异常（数据损坏）";
    if (has(@"cancelled") || has(@"canceled")) return @"已取消";
    if (has(@"entry is a directory")) return @"这是一个文件夹，不能当文件读取";
    if (has(@"没有打开的压缩包")) return raw;
    if (has(@"unknown strategy") || has(@"unknown format")) return @"不支持的参数";
    return raw;
}

static int fk_u8(NSData *d, NSUInteger i) {
    return ((const uint8_t *)d.bytes)[i];
}

NSString *FKHexDump(NSData *d, NSUInteger maxBytes) {
    NSUInteger total = d.length, n = MIN(total, maxBytes);
    const uint8_t *b = (const uint8_t *)d.bytes;
    NSMutableString *sb = [NSMutableString stringWithCapacity:(n / 16) * 80 + 16];
    NSUInteger off = 0;
    while (off < n) {
        NSUInteger end = MIN(off + 16, n);
        [sb appendFormat:@"%08lx  ", (unsigned long)off];
        for (NSUInteger i = 0; i < 16; i++) {
            if (off + i < end) [sb appendFormat:@"%02x ", b[off + i]];
            else [sb appendString:@"   "];
            if (i == 7) [sb appendString:@" "];
        }
        [sb appendString:@" |"];
        for (NSUInteger i = off; i < end; i++) {
            uint8_t c = b[i];
            [sb appendFormat:@"%c", (c >= 0x20 && c <= 0x7E) ? c : '.'];
        }
        [sb appendString:@"|\n"];
        off = end;
    }
    return sb;
}

BOOL FKLooksLikeImage(NSData *d) {
    NSUInteger n = d.length;
    if (n >= 8 && fk_u8(d, 0) == 0x89 && fk_u8(d, 1) == 0x50 && fk_u8(d, 2) == 0x4E && fk_u8(d, 3) == 0x47) return YES;
    if (n >= 3 && fk_u8(d, 0) == 0xFF && fk_u8(d, 1) == 0xD8 && fk_u8(d, 2) == 0xFF) return YES;
    if (n >= 6 && fk_u8(d, 0) == 'G' && fk_u8(d, 1) == 'I' && fk_u8(d, 2) == 'F' && fk_u8(d, 3) == '8') return YES;
    if (n >= 26 && fk_u8(d, 0) == 'B' && fk_u8(d, 1) == 'M' &&
        fk_u8(d, 6) == 0 && fk_u8(d, 7) == 0 && fk_u8(d, 8) == 0 && fk_u8(d, 9) == 0) {
        uint32_t dib = (uint32_t)fk_u8(d, 14) | ((uint32_t)fk_u8(d, 15) << 8) |
                       ((uint32_t)fk_u8(d, 16) << 16) | ((uint32_t)fk_u8(d, 17) << 24);
        if (dib == 12 || dib == 40 || dib == 52 || dib == 56 || dib == 108 || dib == 124) return YES;
    }
    if (n >= 12 && fk_u8(d, 0) == 'R' && fk_u8(d, 1) == 'I' && fk_u8(d, 2) == 'F' && fk_u8(d, 3) == 'F' &&
        fk_u8(d, 8) == 'W' && fk_u8(d, 9) == 'E' && fk_u8(d, 10) == 'B' && fk_u8(d, 11) == 'P') return YES;
    return NO;
}

BOOL FKIsLikelyBinary(NSData *d) {
    NSUInteger n = MIN(d.length, (NSUInteger)4096);
    if (n == 0) return NO;
    const uint8_t *b = (const uint8_t *)d.bytes;
    NSUInteger ctrl = 0;
    for (NSUInteger i = 0; i < n; i++) {
        uint8_t c = b[i];
        if (c == 0) return YES;
        // text-mode controls are fine: \b \t \n \f \r and ESC (ANSI colour logs are text!)
        if (c == 0x08 || c == 0x09 || c == 0x0A || c == 0x0C || c == 0x0D || c == 0x1B) continue;
        if (c < 0x20 || c == 0x7F) ctrl++;
    }
    if (ctrl * 100 > n * 5) return YES;
    // no control bytes at all: if it decodes cleanly as UTF-8 it is text even when short
    return NO;
}

NSString *FKDecodeText(NSData *d) {
    NSUInteger n = d.length;
    if (n == 0) return @"";
    const uint8_t *b = (const uint8_t *)d.bytes;
    if (n >= 3 && b[0] == 0xEF && b[1] == 0xBB && b[2] == 0xBF) {
        NSString *s = [[NSString alloc] initWithData:[d subdataWithRange:NSMakeRange(3, n - 3)] encoding:NSUTF8StringEncoding];
        if (s) return s;
    }
    if (n >= 2 && b[0] == 0xFF && b[1] == 0xFE) {
        NSString *s = [[NSString alloc] initWithData:[d subdataWithRange:NSMakeRange(2, (n - 2) & ~(NSUInteger)1)] encoding:NSUTF16LittleEndianStringEncoding];
        if (s) return s;
    }
    if (n >= 2 && b[0] == 0xFE && b[1] == 0xFF) {
        NSString *s = [[NSString alloc] initWithData:[d subdataWithRange:NSMakeRange(2, (n - 2) & ~(NSUInteger)1)] encoding:NSUTF16BigEndianStringEncoding];
        if (s) return s;
    }
    NSString *s = [[NSString alloc] initWithData:d encoding:NSUTF8StringEncoding];
    if (s) return s;
    // the preview was cut in the middle of a UTF-8 sequence? drop up to 3 trailing bytes
    for (NSUInteger k = 1; k <= 3 && n > k; k++) {
        s = [[NSString alloc] initWithData:[d subdataWithRange:NSMakeRange(0, n - k)] encoding:NSUTF8StringEncoding];
        if (s) return s;
    }
    // same for GB18030/GBK: a 2-byte or 4-byte sequence may straddle the cut
    NSStringEncoding gb = CFStringConvertEncodingToNSStringEncoding(kCFStringEncodingGB_18030_2000);
    s = [[NSString alloc] initWithData:d encoding:gb];
    if (s) return s;
    for (NSUInteger k = 1; k <= 3 && n > k; k++) {
        s = [[NSString alloc] initWithData:[d subdataWithRange:NSMakeRange(0, n - k)] encoding:gb];
        if (s) return s;
    }
    return [[NSString alloc] initWithData:d encoding:NSISOLatin1StringEncoding] ?: @"";
}

NSString *FKWrapLongLines(NSString *text, NSUInteger maxCol) {
    if (text.length <= maxCol) return text ?: @"";
    if ([text rangeOfString:@"\n"].location != NSNotFound) return text;
    // a single line of hundreds of KiB makes TextKit (iOS 15) stall laying out one paragraph
    NSMutableString *out = [NSMutableString stringWithCapacity:text.length + text.length / maxCol + 8];
    NSUInteger i = 0, n = text.length;
    while (i < n) {
        NSUInteger len = MIN(maxCol, n - i);
        [out appendString:[text substringWithRange:NSMakeRange(i, len)]];
        [out appendString:@"\n"];
        i += len;
    }
    return out;
}

/// 16 MP ≈ 4096×4096: RGBA decode peak ≈ 64 MB + buffers — safe on 2–3 GB phones with the
/// archive session and FCM tables also in memory.
static const long long FK_MAX_IMAGE_PIXELS = 16000000LL;

UIImage * _Nullable FKDecodeImage(NSData *data, NSString **errorText, long long *outOrigW, long long *outOrigH) {
    if (errorText) *errorText = nil;
    if (outOrigW) *outOrigW = 0;
    if (outOrigH) *outOrigH = 0;
    if (data.length == 0) return nil;
    CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
    if (!src) {
        if (errorText) *errorText = @"无法识别的图片数据";
        return nil;
    }
    UIImage *out = nil;
    CFDictionaryRef props = CGImageSourceCopyPropertiesAtIndex(src, 0, NULL);
    if (props) {
        NSNumber *w = (__bridge NSNumber *)CFDictionaryGetValue(props, kCGImagePropertyPixelWidth);
        NSNumber *h = (__bridge NSNumber *)CFDictionaryGetValue(props, kCGImagePropertyPixelHeight);
        CFRelease(props);
        long long ww = [w isKindOfClass:[NSNumber class]] ? w.longLongValue : 0;
        long long hh = [h isKindOfClass:[NSNumber class]] ? h.longLongValue : 0;
        if (ww <= 0 || hh <= 0) { CFRelease(src); return nil; }
        if (outOrigW) *outOrigW = ww;
        if (outOrigH) *outOrigH = hh;
        if (ww > FK_MAX_IMAGE_PIXELS || hh > FK_MAX_IMAGE_PIXELS || ww * hh > FK_MAX_IMAGE_PIXELS) {
            if (errorText) *errorText = [NSString stringWithFormat:@"图片分辨率过大（%lld×%lld），改为十六进制预览", ww, hh];
            CFRelease(src);
            return nil;
        }
    }
    NSDictionary *opts = @{
        (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
        (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
        (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(2048),
    };
    CGImageRef img = CGImageSourceCreateThumbnailAtIndex(src, 0, (__bridge CFDictionaryRef)opts);
    if (img) {
        out = [UIImage imageWithCGImage:img];
        CGImageRelease(img);
    } else if (errorText) {
        *errorText = @"图片解码失败，改为十六进制预览";
    }
    CFRelease(src);
    return out;
}

NSString *FKSanitize(NSString *name) {
    if (!name) return @"item";
    NSMutableString *s = [NSMutableString stringWithCapacity:name.length];
    NSCharacterSet *bad = [NSCharacterSet characterSetWithCharactersInString:@"\\/:*?\"<>|"];
    for (NSUInteger i = 0; i < name.length; i++) {
        unichar c = [name characterAtIndex:i];
        if (c < 0x20 || c == 0x7F || (c >= 0x80 && c <= 0x9F) || [bad characterIsMember:c]) [s appendString:@"_"];
        else [s appendFormat:@"%C", c];
    }
    NSString *t = [s stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
    while (t.length > 0 && ([t hasSuffix:@"."] || [t hasSuffix:@" "])) t = [t substringToIndex:t.length - 1];
    if (t.length == 0 || [t isEqualToString:@"."] || [t isEqualToString:@".."]) return @"item";
    // keep the UTF-8 name within 240 bytes (most file systems cap components at 255)
    if (t.UTF8String && strlen(t.UTF8String) > 240) {
        NSData *d = [t dataUsingEncoding:NSUTF8StringEncoding];
        const uint8_t *db = (const uint8_t *)d.bytes;
        NSUInteger cut = 240;
        while (cut > 0 && (db[cut] & 0xC0) == 0x80) cut--;
        NSString *clipped = [[NSString alloc] initWithData:[d subdataWithRange:NSMakeRange(0, cut)] encoding:NSUTF8StringEncoding];
        if (clipped.length > 0) t = clipped;
    }
    return t;
}
