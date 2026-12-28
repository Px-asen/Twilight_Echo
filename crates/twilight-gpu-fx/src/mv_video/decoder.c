// FFmpeg owns codec state. The host owns the sole, already-authorized byte source.
#include <libavformat/avformat.h>
#include <libavcodec/avcodec.h>
#include <libavutil/hwcontext.h>
#include <libavutil/imgutils.h>
#include <libavutil/pixdesc.h>
#include <libswscale/swscale.h>
#include <math.h>

typedef int (*ReadAt)(void *, int64_t, uint8_t *, int);
typedef struct {
    AVFormatContext *format;
    AVIOContext *io;
    AVCodecContext *codec;
    AVPacket *packet;
    // What the codec returned, and its copy in system memory if a GPU decoded it.
    AVFrame *frame, *copy;
    // The one of the two whose pixels te_movie_bgra reads.
    AVFrame *picture;
    AVBufferRef *device;
    enum AVPixelFormat device_format;
    struct SwsContext *scale;
    ReadAt read;
    void *source;
    int64_t length, offset, start;
    int video, draining;
    double step, next_pts;
    // Pictures before this time were already shown when decoding started over.
    double resume_at;
    // Whether a picture was returned since the last seek.
    int started;
} Movie;

// Tried in order. Each needs a driver that is present and knows the codec.
static const enum AVHWDeviceType accelerators[] = {
#ifdef __APPLE__
    AV_HWDEVICE_TYPE_VIDEOTOOLBOX,
#else
    AV_HWDEVICE_TYPE_VAAPI,
    AV_HWDEVICE_TYPE_CUDA,
    AV_HWDEVICE_TYPE_VULKAN,
#endif
};

static enum AVPixelFormat pick_format(AVCodecContext *codec, const enum AVPixelFormat *formats) {
    Movie *m = codec->opaque;
    for (const enum AVPixelFormat *f = formats; *f != AV_PIX_FMT_NONE; f++)
        if (*f == m->device_format) return *f;
    // The GPU does not support this profile or size. FFmpeg also asks again
    // without the hardware format when setting it up failed.
    for (const enum AVPixelFormat *f = formats; *f != AV_PIX_FMT_NONE; f++) {
        const AVPixFmtDescriptor *description = av_pix_fmt_desc_get(*f);
        if (description && !(description->flags & AV_PIX_FMT_FLAG_HWACCEL)) return *f;
    }
    return AV_PIX_FMT_NONE;
}

static int open_codec(Movie *m, const AVCodec *decoder) {
    AVStream *video = m->format->streams[m->video];
    avcodec_free_context(&m->codec);
    m->codec = avcodec_alloc_context3(decoder);
    if (!m->codec) return AVERROR(ENOMEM);
    int r = avcodec_parameters_to_context(m->codec, video->codecpar);
    if (r < 0) return r;
    m->codec->max_pixels = 8192LL * 4320;
    m->codec->thread_count = 4;
    m->codec->pkt_timebase = video->time_base;
    if (m->device) {
        m->codec->opaque = m;
        m->codec->get_format = pick_format;
        m->codec->hw_device_ctx = av_buffer_ref(m->device);
        if (!m->codec->hw_device_ctx) return AVERROR(ENOMEM);
    }
    return avcodec_open2(m->codec, decoder, NULL);
}

static int open_software_codec(Movie *m) {
    av_buffer_unref(&m->device);
    m->device_format = AV_PIX_FMT_NONE;
    const AVCodec *decoder = avcodec_find_decoder(m->format->streams[m->video]->codecpar->codec_id);
    return decoder ? open_codec(m, decoder) : AVERROR_DECODER_NOT_FOUND;
}

static int open_hardware_codec(Movie *m) {
    enum AVCodecID id = m->format->streams[m->video]->codecpar->codec_id;
    for (size_t i = 0; i < FF_ARRAY_ELEMS(accelerators); i++) {
        // A codec can have several decoders, of which the preferred one may
        // only run on the CPU.
        const AVCodec *decoder;
        void *position = NULL;
        while ((decoder = av_codec_iterate(&position))) {
            if (decoder->id != id || !av_codec_is_decoder(decoder)) continue;
            const AVCodecHWConfig *config;
            for (int n = 0; (config = avcodec_get_hw_config(decoder, n)); n++)
                if (config->device_type == accelerators[i]
                    && (config->methods & AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX)) break;
            if (!config) continue;
            if (av_hwdevice_ctx_create(&m->device, accelerators[i], NULL, NULL, 0) < 0) break;
            m->device_format = config->pix_fmt;
            if (open_codec(m, decoder) >= 0) return 0;
            av_buffer_unref(&m->device);
        }
    }
    return AVERROR(ENOSYS);
}

static int read_packet(void *opaque, uint8_t *buf, int count) {
    Movie *m = opaque;
    if (m->offset == m->length) return AVERROR_EOF;
    int bytes = m->read(m->source, m->offset, buf, (int)FFMIN(count, m->length - m->offset));
    if (bytes < 0) return AVERROR_EXIT;
    if (!bytes) return AVERROR(EIO);
    m->offset += bytes;
    return bytes;
}

static int64_t seek_byte(void *opaque, int64_t offset, int whence) {
    Movie *m = opaque;
    whence &= ~AVSEEK_FORCE;
    if (whence == AVSEEK_SIZE) return m->length;
    int64_t base;
    switch (whence) {
        case SEEK_SET: base = 0; break;
        case SEEK_CUR: base = m->offset; break;
        case SEEK_END: base = m->length; break;
        default: return AVERROR(EINVAL);
    }
    if (offset < -base || offset > m->length - base) return AVERROR(EINVAL);
    return m->offset = base + offset;
}

static int deny_external(AVFormatContext *s, AVIOContext **pb, const char *url,
                         int flags, AVDictionary **options) {
    (void)s; (void)pb; (void)url; (void)flags; (void)options;
    return AVERROR(EACCES);
}

void te_movie_close(Movie *m) {
    if (!m) return;
    sws_freeContext(m->scale);
    av_frame_free(&m->frame);
    av_frame_free(&m->copy);
    av_packet_free(&m->packet);
    avcodec_free_context(&m->codec);
    av_buffer_unref(&m->device);
    avformat_close_input(&m->format);
    if (m->io) av_freep(&m->io->buffer);
    avio_context_free(&m->io);
    av_free(m);
}

int te_movie_open(Movie **out, void *source, ReadAt read, int64_t length, int hardware,
                  int *width, int *height, double *duration) {
    Movie *m = *out = av_mallocz(sizeof(Movie));
    if (!m) return AVERROR(ENOMEM);
    m->source = source; m->read = read; m->length = length;
    m->device_format = AV_PIX_FMT_NONE;
    m->resume_at = -INFINITY;
    uint8_t *buffer = av_malloc(65536);
    if (!buffer) return AVERROR(ENOMEM);
    m->io = avio_alloc_context(buffer, 65536, 0, m, read_packet, NULL, seek_byte);
    if (!m->io) { av_free(buffer); return AVERROR(ENOMEM); }
    m->format = avformat_alloc_context();
    if (!m->format) return AVERROR(ENOMEM);
    m->format->pb = m->io;
    m->format->flags |= AVFMT_FLAG_CUSTOM_IO;
    m->format->io_open = deny_external;
    AVDictionary *options = NULL;
    av_dict_set(&options, "format_whitelist", "mov,matroska,webm,avi,mpeg,mpegts,flv,ogg,asf,h264,hevc", 0);
    int r = avformat_open_input(&m->format, NULL, NULL, &options);
    av_dict_free(&options);
    if (r < 0) return r;
    if ((r = avformat_find_stream_info(m->format, NULL)) < 0) return r;
    m->video = av_find_best_stream(m->format, AVMEDIA_TYPE_VIDEO, -1, -1, NULL, 0);
    if (m->video < 0) return m->video;
    AVStream *video = m->format->streams[m->video];
    m->frame = av_frame_alloc(); m->copy = av_frame_alloc(); m->packet = av_packet_alloc();
    if (!m->frame || !m->copy || !m->packet) return AVERROR(ENOMEM);
    if ((!hardware || open_hardware_codec(m) < 0) && (r = open_software_codec(m)) < 0) return r;
    *width = m->codec->width; *height = m->codec->height;
    *duration = video->duration > 0 ? video->duration * av_q2d(video->time_base)
                : FFMAX(m->format->duration, 0) / (double)AV_TIME_BASE;
    m->start = video->start_time == AV_NOPTS_VALUE ? 0 : video->start_time;
    AVRational fps = av_guess_frame_rate(m->format, video, NULL);
    m->step = fps.num > 0 && fps.den > 0 ? av_q2d(av_inv_q(fps)) : 1.0 / 30.0;
    return 0;
}

static int seek_to(Movie *m, double seconds) {
    AVRational tb = m->format->streams[m->video]->time_base;
    double target = m->start + seconds / av_q2d(tb);
    if (!isfinite(target) || target >= (double)INT64_MAX || target < INT64_MIN) return AVERROR(EINVAL);
    int r = av_seek_frame(m->format, m->video, (int64_t)floor(target), AVSEEK_FLAG_BACKWARD);
    if (r < 0) return r;
    avcodec_flush_buffers(m->codec);
    av_packet_unref(m->packet); av_frame_unref(m->frame); av_frame_unref(m->copy);
    m->picture = NULL;
    m->draining = m->started = 0; m->next_pts = seconds;
    return 0;
}

int te_movie_seek(Movie *m, double seconds) {
    m->resume_at = -INFINITY;
    return seek_to(m, seconds);
}

static int next_picture(Movie *m, double *pts, double *duration) {
    AVFrame *f = m->frame;
    m->picture = NULL;
    for (;;) {
        int r = avcodec_receive_frame(m->codec, f);
        if (!r) break;
        if (r == AVERROR_EOF) return 0;
        if (r != AVERROR(EAGAIN) || m->draining) return r;
        r = av_read_frame(m->format, m->packet);
        if (r == AVERROR_EOF) {
            if (m->io->error < 0 && m->io->error != AVERROR_EOF) return m->io->error;
            m->draining = 1;
            r = avcodec_send_packet(m->codec, NULL);
        } else if (r >= 0) {
            if (m->packet->stream_index == m->video) r = avcodec_send_packet(m->codec, m->packet);
            av_packet_unref(m->packet);
        }
        if (r < 0) return r;
    }
    if (f->format == m->device_format) {
        av_frame_unref(m->copy);
        int r = av_hwframe_transfer_data(m->copy, f, 0);
        if (r < 0 || (r = av_frame_copy_props(m->copy, f)) < 0) return r;
        m->picture = m->copy;
    } else {
        m->picture = f;
    }
    double tb = av_q2d(m->format->streams[m->video]->time_base);
    *pts = f->best_effort_timestamp == AV_NOPTS_VALUE ? m->next_pts
            : ((double)f->best_effort_timestamp - m->start) * tb;
#if LIBAVUTIL_VERSION_MAJOR >= 58
    int64_t ticks = f->duration;
#else
    int64_t ticks = f->pkt_duration;
#endif
    *duration = ticks > 0 ? ticks * tb : m->step;
    m->next_pts = *pts + *duration;
    return 1;
}

int te_movie_next(Movie *m, int *width, int *height, double *pts, double *duration) {
    for (;;) {
        double expected = m->next_pts;
        int started = m->started;
        int r = next_picture(m, pts, duration);
        if (r < 0 && m->device && !(m->io->error < 0 && m->io->error != AVERROR_EOF)) {
            // The driver gave up. Go on from the same picture on the CPU.
            if ((r = open_software_codec(m)) < 0 || (r = seek_to(m, FFMAX(expected, 0))) < 0) return r;
            // After a seek the caller wants every picture from the keyframe on.
            if (started) m->resume_at = expected - m->step * 0.5;
            continue;
        }
        if (r <= 0) return r;
        if (*pts < m->resume_at) continue;
        m->resume_at = -INFINITY; m->started = 1;
        *width = m->picture->width; *height = m->picture->height;
        return 1;
    }
}

// The accelerator that decoded the last picture, or NULL for the CPU.
const char *te_movie_accelerator(const Movie *m) {
    if (!m->device || !m->picture || m->picture != m->copy) return NULL;
    return av_hwdevice_get_type_name(((AVHWDeviceContext *)m->device->data)->type);
}

int te_movie_bgra(Movie *m, uint8_t *dst, size_t length) {
    AVFrame *f = m->picture;
    if (!f || f->width <= 0 || f->height <= 0 || length != (size_t)f->width * f->height * 4) return AVERROR(EINVAL);
    m->scale = sws_getCachedContext(m->scale, f->width, f->height, f->format,
        f->width, f->height, AV_PIX_FMT_BGRA, SWS_BILINEAR, NULL, NULL, NULL);
    if (!m->scale) return AVERROR(ENOMEM);
    int matrix = f->colorspace == AVCOL_SPC_UNSPECIFIED ? (f->height >= 720 ? SWS_CS_ITU709 : SWS_CS_ITU601) : f->colorspace;
    const int *coeff = sws_getCoefficients(matrix);
    sws_setColorspaceDetails(m->scale, coeff, f->color_range == AVCOL_RANGE_JPEG, coeff, 1, 0, 65536, 65536);
    uint8_t *planes[4] = {dst}; int strides[4] = {4 * f->width};
    int rows = sws_scale(m->scale, (const uint8_t *const *)f->data, f->linesize, 0, f->height, planes, strides);
    return rows == f->height ? 0 : AVERROR_INVALIDDATA;
}
