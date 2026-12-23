// SPDX-License-Identifier: GPL-3.0-or-later
// The decoder of a phone's video, in hardware where a device can. For linux_video_codec.cpp
// only.
#pragma once

#include "linux_video_codec.h"
#include "linux_video_ffmpeg.h"

#include <cstddef>
#include <memory>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

namespace {

struct Decoder
{
    const Api& functions = api();
    AVCodecContext* context = nullptr;
    AVBufferRef* device = nullptr;
    AVFrame* software = nullptr;
    AVFrame* hardware = nullptr;
    AVPacket* packet = nullptr;
    AVPixelFormat format = AV_PIX_FMT_NONE;
    std::vector<uint8_t> interleaved_uv;

    ~Decoder()
    {
        functions.packet_free(&packet);
        functions.frame_free(&hardware);
        functions.frame_free(&software);
        functions.free_context(&context);
        functions.buffer_unref(&device);
    }

    static AVPixelFormat choose_format(AVCodecContext* context, const AVPixelFormat* offered)
    {
        const auto wanted = static_cast<Decoder*>(context->opaque)->format;
        for (; *offered != AV_PIX_FMT_NONE; ++offered)
            if (*offered == wanted) return wanted;
        return AV_PIX_FMT_NONE;
    }

    void open(const AVCodec* codec)
    {
        context->thread_count = 1;
        context->flags |= AV_CODEC_FLAG_LOW_DELAY;
        functions.check(functions.open(context, codec, nullptr), "Open video decoder");
        software = functions.frame_alloc();
        hardware = functions.frame_alloc();
        packet = functions.packet_alloc();
        if (!software || !hardware || !packet) throw std::bad_alloc();
    }

    void initialize(const AVCodec* codec, const AVCodecHWConfig& configuration, const std::string& device_id = {})
    {
        create_device(functions, configuration.device_type, device_id, &device);
        context = functions.alloc_context(codec);
        if (!context) throw std::bad_alloc();
        context->hw_device_ctx = functions.buffer_ref(device);
        if (!context->hw_device_ctx) throw std::bad_alloc();
        format = configuration.pix_fmt;
        context->opaque = this;
        context->get_format = choose_format;
        open(codec);
    }

    void initialize_software(const AVCodec* codec)
    {
        context = functions.alloc_context(codec);
        if (!context) throw std::bad_alloc();
        open(codec);
    }
};

G7LinkDecodedNv12 decoded_picture(Decoder& decoder, AVFrame* picture)
{
    decoder.functions.check(decoder.functions.crop(picture, 0), "Crop decoded picture");
    const int width = picture->width & ~1;
    const int height = picture->height & ~1;
    if (width <= 0 || height <= 0 || !picture->data[0] || !picture->data[1] || picture->linesize[0] < width)
        throw std::runtime_error("Unsupported decoded picture layout");
    const uint8_t* uv = picture->data[1];
    int uv_stride = picture->linesize[1];
    if (picture->format == AV_PIX_FMT_YUV420P || picture->format == AV_PIX_FMT_YUVJ420P) {
        const int half_width = width / 2;
        if (!picture->data[2] || picture->linesize[1] < half_width || picture->linesize[2] < half_width)
            throw std::runtime_error("Unsupported decoded picture layout");
        decoder.interleaved_uv.resize(static_cast<size_t>(width) * (height / 2));
        for (int row = 0; row < height / 2; ++row) {
            const auto* u = picture->data[1] + static_cast<size_t>(row) * picture->linesize[1];
            const auto* v = picture->data[2] + static_cast<size_t>(row) * picture->linesize[2];
            auto* destination = decoder.interleaved_uv.data() + static_cast<size_t>(row) * width;
            for (int x = 0; x < half_width; ++x) {
                destination[2 * x] = u[x];
                destination[2 * x + 1] = v[x];
            }
        }
        uv = decoder.interleaved_uv.data();
        uv_stride = width;
    } else if (picture->format != AV_PIX_FMT_NV12 || uv_stride < width) {
        throw std::runtime_error("Unsupported decoded picture layout");
    }
    return {picture->data[0], uv, width, height,
            picture->linesize[0], uv_stride,
            picture->colorspace == AVCOL_SPC_BT470BG || picture->colorspace == AVCOL_SPC_SMPTE170M,
            picture->color_range == AVCOL_RANGE_JPEG || picture->format == AV_PIX_FMT_YUVJ420P};
}

struct DecoderCandidate
{
    AVCodecHWConfig configuration;
    std::string device;
};

struct DecoderSelection
{
    const Api& functions = api();
    const AVCodec* codec;
    std::vector<DecoderCandidate> candidates;
    size_t next_candidate = 0;
    bool software_attempted = false;
    std::unique_ptr<Decoder> current;

    explicit DecoderSelection(bool hevc) : codec(functions.find_decoder(hevc ? "hevc" : "h264"))
    {
        if (!codec) throw std::runtime_error("Video decoder is unavailable");
        for (int i = 0; const auto* configuration = functions.hw_config(codec, i); ++i) {
            if (!(configuration->methods & AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX)) continue;
            if (configuration->device_type != AV_HWDEVICE_TYPE_CUDA
                && configuration->device_type != AV_HWDEVICE_TYPE_VAAPI
                && configuration->device_type != AV_HWDEVICE_TYPE_QSV) continue;
            for (const auto& device : video_devices(configuration->device_type))
                candidates.push_back({*configuration, device});
        }
        select_next(true);
    }

    void select_next(bool allow_software = false)
    {
        current.reset();
        std::string failures;
        while (next_candidate < candidates.size()) {
            const auto& candidate = candidates[next_candidate++];
            try {
                auto decoder = std::make_unique<Decoder>();
                decoder->initialize(codec, candidate.configuration, candidate.device);
                current = std::move(decoder);
                return;
            } catch (const std::exception& failure) {
                failures += candidate.device + ": " + failure.what() + "; ";
            }
        }
        if (allow_software && !software_attempted) {
            software_attempted = true;
            auto decoder = std::make_unique<Decoder>();
            decoder->initialize_software(codec);
            current = std::move(decoder);
            return;
        }
        throw std::runtime_error(failures.empty() ? "No hardware decoder is available" : failures);
    }

    Decoder& active()
    {
        if (!current) throw std::runtime_error("Video decoding options exhausted");
        return *current;
    }
};

} // namespace
