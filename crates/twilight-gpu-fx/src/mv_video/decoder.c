// FFmpeg owns codec state. The host owns the sole, already-authorized byte source.
#include <libavformat/avformat.h>
#include <libavcodec/avcodec.h>
#include <libavutil/imgutils.h>
#include <libswscale/swscale.h>
#include <math.h>

typedef int (*ReadAt)(void *, int64_t, uint8_t *, int);
typedef struct {
    AVFormatContext *format;
    AVIOContext *io;
    AVCodecContext *codec;
    AVPacket *packet;
    AVFrame *frame;
    struct SwsContext *scale;
    ReadAt read;
    void *source;
    int64_t length, offset, start;
    int video, draining;
    double step, next_pts;
} Movie;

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
    av_packet_free(&m->packet);
    avcodec_free_context(&m->codec);
    avformat_close_input(&m->format);
    if (m->io) av_freep(&m->io->buffer);
    avio_context_free(&m->io);
    av_free(m);
}

int te_movie_open(Movie **out, void *source, ReadAt read, int64_t length,
                  int *width, int *height, double *duration) {
    Movie *m = *out = av_mallocz(sizeof(Movie));
    if (!m) return AVERROR(ENOMEM);
    m->source = source; m->read = read; m->length = length;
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
    const AVCodec *decoder = NULL;
    m->video = av_find_best_stream(m->format, AVMEDIA_TYPE_VIDEO, -1, -1, &decoder, 0);
    if (m->video < 0) return m->video;
    AVStream *video = m->format->streams[m->video];
    m->codec = avcodec_alloc_context3(decoder);
    m->frame = av_frame_alloc(); m->packet = av_packet_alloc();
    if (!m->codec || !m->frame || !m->packet) return AVERROR(ENOMEM);
    if ((r = avcodec_parameters_to_context(m->codec, video->codecpar)) < 0) return r;
    m->codec->max_pixels = 8192LL * 4320;
    m->codec->thread_count = 4;
    m->codec->pkt_timebase = video->time_base;
    if ((r = avcodec_open2(m->codec, decoder, NULL)) < 0) return r;
    *width = m->codec->width; *height = m->codec->height;
    *duration = video->duration > 0 ? video->duration * av_q2d(video->time_base)
                : FFMAX(m->format->duration, 0) / (double)AV_TIME_BASE;
    m->start = video->start_time == AV_NOPTS_VALUE ? 0 : video->start_time;
    AVRational fps = av_guess_frame_rate(m->format, video, NULL);
    m->step = fps.num > 0 && fps.den > 0 ? av_q2d(av_inv_q(fps)) : 1.0 / 30.0;
    return 0;
}

int te_movie_seek(Movie *m, double seconds) {
    AVRational tb = m->format->streams[m->video]->time_base;
    double target = m->start + seconds / av_q2d(tb);
    if (!isfinite(target) || target >= (double)INT64_MAX || target < INT64_MIN) return AVERROR(EINVAL);
    int r = av_seek_frame(m->format, m->video, (int64_t)floor(target), AVSEEK_FLAG_BACKWARD);
    if (r < 0) return r;
    avcodec_flush_buffers(m->codec);
    av_packet_unref(m->packet); av_frame_unref(m->frame);
    m->draining = 0; m->next_pts = seconds;
    return 0;
}

int te_movie_next(Movie *m, int *width, int *height, double *pts, double *duration) {
    AVFrame *f = m->frame;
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
    *width = f->width; *height = f->height;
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

int te_movie_bgra(Movie *m, uint8_t *dst, size_t length) {
    AVFrame *f = m->frame;
    if (f->width <= 0 || f->height <= 0 || length != (size_t)f->width * f->height * 4) return AVERROR(EINVAL);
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
