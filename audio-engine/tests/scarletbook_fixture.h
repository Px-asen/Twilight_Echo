#pragma once
// Shared synthetic disc used by the engine reader tests and the application playback gate.
#include <algorithm>
#include <array>
#include <cassert>
#include <cstdint>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <string>
#include <vector>

namespace twilight::test_media {

inline void writeLe32To(uint8_t* data, uint32_t value) {
  data[0] = static_cast<uint8_t>(value & 0xff);
  data[1] = static_cast<uint8_t>((value >> 8) & 0xff);
  data[2] = static_cast<uint8_t>((value >> 16) & 0xff);
  data[3] = static_cast<uint8_t>((value >> 24) & 0xff);
}

inline void writeBe32To(uint8_t* data, uint32_t value) {
  data[0] = static_cast<uint8_t>((value >> 24) & 0xff);
  data[1] = static_cast<uint8_t>((value >> 16) & 0xff);
  data[2] = static_cast<uint8_t>((value >> 8) & 0xff);
  data[3] = static_cast<uint8_t>(value & 0xff);
}

inline void writeDirectoryRecord(
    std::vector<uint8_t>& directory,
    size_t offset,
    uint32_t extent,
    uint32_t size,
    bool isDirectory,
    const std::string& name) {
  const size_t nameLength = name.size();
  const size_t recordLength = 33 + nameLength + ((nameLength % 2) == 0 ? 1 : 0);
  assert(offset + recordLength <= directory.size());
  directory[offset] = static_cast<uint8_t>(recordLength);
  writeLe32To(directory.data() + offset + 2, extent);
  writeBe32To(directory.data() + offset + 6, extent);
  writeLe32To(directory.data() + offset + 10, size);
  writeBe32To(directory.data() + offset + 14, size);
  directory[offset + 25] = isDirectory ? 0x02 : 0x00;
  directory[offset + 28] = 1;
  directory[offset + 31] = 1;
  directory[offset + 32] = static_cast<uint8_t>(nameLength);
  std::copy(name.begin(), name.end(), directory.begin() + static_cast<std::ptrdiff_t>(offset + 33));
}

inline void writeSpecialDirectoryRecord(
    std::vector<uint8_t>& directory,
    size_t offset,
    uint32_t extent,
    uint32_t size,
    uint8_t name) {
  directory[offset] = 34;
  writeLe32To(directory.data() + offset + 2, extent);
  writeBe32To(directory.data() + offset + 6, extent);
  writeLe32To(directory.data() + offset + 10, size);
  writeBe32To(directory.data() + offset + 14, size);
  directory[offset + 25] = 0x02;
  directory[offset + 28] = 1;
  directory[offset + 31] = 1;
  directory[offset + 32] = 1;
  directory[offset + 33] = name;
}

inline void writeBe16To(uint8_t* data, uint16_t value) {
  data[0] = static_cast<uint8_t>((value >> 8) & 0xff);
  data[1] = static_cast<uint8_t>(value & 0xff);
}

// Writes one Scarletbook audio sector at `sector` with a single audio packet
// carrying `payload`. Non-DST sectors carry a 3-byte frame-info entry, DST
// sectors a 4-byte one, matching the on-disc layout.
inline void writeScarletbookAudioSector(
    std::vector<uint8_t>& image,
    uint32_t lsn,
    bool dst,
    bool frameStart,
    const std::vector<uint8_t>& payload) {
  uint8_t* sector = image.data() + static_cast<size_t>(lsn) * 2048;
  // Header: packet_info_count=1 (bits 7-5), frame_info_count=1 (bits 4-2),
  // dst_encoded (bit 0).
  sector[0] = static_cast<uint8_t>(0x20 | 0x04 | (dst ? 0x01 : 0x00));
  // Packet info: frame_start (bit 15), data_type=2 audio (bits 13-11),
  // packet_length (bits 10-0).
  const uint16_t length = static_cast<uint16_t>(payload.size());
  sector[1] = static_cast<uint8_t>((frameStart ? 0x80 : 0x00) | (2 << 3) | ((length >> 8) & 0x07));
  sector[2] = static_cast<uint8_t>(length & 0xff);
  // Frame info: timecode (m/s/f) + DST channel byte.
  const size_t frameInfoSize = dst ? 4 : 3;
  const size_t payloadOffset = 1 + 2 + frameInfoSize;
  std::copy(payload.begin(), payload.end(), sector + payloadOffset);
}

// Builds a minimal spec-conformant Scarletbook SACD ISO: ISO9660 descriptor +
// SACD directory (probe requirements), Master TOC at LSN 510 ("SACDMTOC"),
// master text at 511 ("SACDText"), a 2CH area TOC at 520 and an MC area TOC
// at 530 with SACDTTxt / SACDTRL1 / SACDTRL2 sectors, and audio sectors.
inline std::filesystem::path writeScarletbookIsoFixture(const std::string& name, bool dstStereoArea, int year = 2020,
                                              size_t pcmSectorBytes = 32, size_t multichannelSectorBytes = 30) {
  const auto path = std::filesystem::temp_directory_path() / name;
  constexpr uint32_t kRootSector = 20;
  constexpr uint32_t kSacdSector = 21;
  constexpr uint32_t kSectorSize = 2048;
  constexpr uint32_t kTwoChTocLsn = 520;
  constexpr uint32_t kMcTocLsn = 530;
  constexpr uint32_t kTrack1Lsn = 540;
  constexpr uint32_t kTrack2Lsn = 542;
  constexpr uint32_t kMcTrackLsn = 544;
  std::vector<uint8_t> image(560 * kSectorSize, 0);

  // --- ISO9660 wrapper (satisfies the probe) ---
  uint8_t* pvd = image.data() + 16 * kSectorSize;
  pvd[0] = 1;
  std::memcpy(pvd + 1, "CD001", 5);
  pvd[6] = 1;
  writeLe32To(pvd + 156 + 2, kRootSector);
  writeBe32To(pvd + 156 + 6, kRootSector);
  writeLe32To(pvd + 156 + 10, kSectorSize);
  writeBe32To(pvd + 156 + 14, kSectorSize);
  pvd[156] = 34;
  pvd[156 + 25] = 0x02;
  pvd[156 + 28] = 1;
  pvd[156 + 31] = 1;
  pvd[156 + 32] = 1;
  uint8_t* terminator = image.data() + 17 * kSectorSize;
  terminator[0] = 255;
  std::memcpy(terminator + 1, "CD001", 5);
  terminator[6] = 1;

  std::vector<uint8_t> root(kSectorSize, 0);
  writeSpecialDirectoryRecord(root, 0, kRootSector, kSectorSize, 0);
  writeSpecialDirectoryRecord(root, 34, kRootSector, kSectorSize, 1);
  writeDirectoryRecord(root, 68, kSacdSector, kSectorSize, true, "SACD");
  std::copy(root.begin(), root.end(), image.begin() + kRootSector * kSectorSize);

  std::vector<uint8_t> sacd(kSectorSize, 0);
  writeSpecialDirectoryRecord(sacd, 0, kSacdSector, kSectorSize, 0);
  writeSpecialDirectoryRecord(sacd, 34, kRootSector, kSectorSize, 1);
  writeDirectoryRecord(sacd, 68, 510, 10 * kSectorSize, false, "MASTER.TOC");
  writeDirectoryRecord(sacd, 112, kTwoChTocLsn, 4 * kSectorSize, false, "TWOCH_AREA.TOC");
  writeDirectoryRecord(sacd, 160, kMcTocLsn, 4 * kSectorSize, false, "MCH_AREA.TOC");
  std::copy(sacd.begin(), sacd.end(), image.begin() + kSacdSector * kSectorSize);

  // --- Master TOC (LSN 510) ---
  uint8_t* mtoc = image.data() + 510 * kSectorSize;
  std::memcpy(mtoc, "SACDMTOC", 8);
  mtoc[8] = 1;   // version major
  mtoc[9] = 20;  // version minor
  std::memcpy(mtoc + 24, "TWILIGHT-0001", 13);  // album_catalog_number
  writeBe32To(mtoc + 64, kTwoChTocLsn);         // area_1_toc_1_start
  writeBe32To(mtoc + 72, kMcTocLsn);            // area_2_toc_1_start
  writeBe16To(mtoc + 84, 4);                    // area_1_toc_size
  writeBe16To(mtoc + 86, 4);                    // area_2_toc_size
  writeBe16To(mtoc + 120, static_cast<uint16_t>(year)); // disc_date_year
  mtoc[122] = 6;
  mtoc[123] = 15;

  // --- Master text (LSN 511) ---
  uint8_t* mtext = image.data() + 511 * kSectorSize;
  std::memcpy(mtext, "SACDText", 8);
  const auto putMasterText = [&](size_t positionOffset, uint16_t position, const char* text) {
    writeBe16To(mtext + positionOffset, position);
    std::memcpy(mtext + position, text, std::strlen(text));
  };
  putMasterText(16, 128, "Twilight Album");   // album_title_position
  putMasterText(20, 160, "Echo Ensemble");    // album_artist_position
  putMasterText(32, 192, "Twilight Disc");    // disc_title_position
  putMasterText(36, 224, "Echo Disc Artist"); // disc_artist_position

  // --- Area TOC writer ---
  const auto writeAreaToc = [&](uint32_t tocLsn,
                                const char* signature,
                                bool dst,
                                uint8_t channels,
                                uint8_t trackCount,
                                uint32_t trackStart,
                                uint32_t trackEnd,
                                const std::vector<uint32_t>& startLsns,
                                const std::vector<uint32_t>& lengthLsns,
                                const std::vector<std::array<uint8_t, 3>>& startTimes,
                                const std::vector<std::array<uint8_t, 3>>& durations,
                                const std::vector<std::pair<std::string, std::string>>& texts) {
    uint8_t* atoc = image.data() + static_cast<size_t>(tocLsn) * kSectorSize;
    std::memcpy(atoc, signature, 8);
    atoc[8] = 1;
    atoc[9] = 20;
    writeBe16To(atoc + 10, 4);          // size in sectors
    atoc[20] = 0x04;                    // sample_frequency: 64 * 44.1 kHz
    atoc[21] = dst ? 0x00 : 0x02;       // frame_format: 0 DST, 2 DSD-3-in-14
    atoc[32] = channels;                // channel_count
    atoc[69] = trackCount;              // track_count
    writeBe32To(atoc + 72, trackStart); // track_start LSN
    writeBe32To(atoc + 76, trackEnd);   // track_end LSN

    // SACDTTxt sector (+1)
    uint8_t* ttxt = image.data() + static_cast<size_t>(tocLsn + 1) * kSectorSize;
    std::memcpy(ttxt, "SACDTTxt", 8);
    uint16_t recordPosition = 256;
    for (uint8_t trackIndex = 0; trackIndex < trackCount; ++trackIndex) {
      writeBe16To(ttxt + 8 + trackIndex * 2, recordPosition);
      uint8_t* record = ttxt + recordPosition;
      record[0] = 2;  // amount: title + performer
      size_t cursor = 4;
      const auto writeEntry = [&](uint8_t type, const std::string& text) {
        record[cursor++] = type;
        record[cursor++] = 0x20;
        std::memcpy(record + cursor, text.data(), text.size());
        cursor += text.size();
        record[cursor++] = 0;  // NUL run separates entries
      };
      writeEntry(0x01, texts[trackIndex].first);
      writeEntry(0x02, texts[trackIndex].second);
      recordPosition = static_cast<uint16_t>(recordPosition + 128);
    }

    // SACDTRL1 sector (+2)
    uint8_t* trl1 = image.data() + static_cast<size_t>(tocLsn + 2) * kSectorSize;
    std::memcpy(trl1, "SACDTRL1", 8);
    for (uint8_t trackIndex = 0; trackIndex < trackCount; ++trackIndex) {
      writeBe32To(trl1 + 8 + trackIndex * 4, startLsns[trackIndex]);
      writeBe32To(trl1 + 1028 + trackIndex * 4, lengthLsns[trackIndex]);
    }

    // SACDTRL2 sector (+3)
    uint8_t* trl2 = image.data() + static_cast<size_t>(tocLsn + 3) * kSectorSize;
    std::memcpy(trl2, "SACDTRL2", 8);
    for (uint8_t trackIndex = 0; trackIndex < trackCount; ++trackIndex) {
      std::memcpy(trl2 + 8 + trackIndex * 4, startTimes[trackIndex].data(), 3);
      std::memcpy(trl2 + 1028 + trackIndex * 4, durations[trackIndex].data(), 3);
    }
  };

  writeAreaToc(
      kTwoChTocLsn, "TWOCHTOC", dstStereoArea, 2, 2, kTrack1Lsn, kMcTrackLsn,
      {kTrack1Lsn, kTrack2Lsn}, {2, 2},
      {{{0, 0, 0}}, {{0, 1, 0}}},
      {{{0, 1, 0}}, {{0, 2, 0}}},
      {{"Song One", "Artist One"}, {"Song Two", "Artist Two"}});
  writeAreaToc(
      kMcTocLsn, "MULCHTOC", false, 6, 1, kMcTrackLsn, kMcTrackLsn + 2,
      {kMcTrackLsn}, {2},
      {{{0, 0, 0}}},
      {{{0, 3, 0}}},
      {{"Surround One", "Artist Multi"}});

  // --- Audio sectors ---
  const auto sequencePayload = [](uint8_t base, size_t size) {
    std::vector<uint8_t> payload(size);
    for (size_t index = 0; index < size; ++index) {
      payload[index] = static_cast<uint8_t>(base + (index & 0x3f));
    }
    return payload;
  };
  if (dstStereoArea) {
    // Track 1: one DST access unit spanning two sectors (frame_start only on
    // the first). Track 2: two single-sector frames, exercising frame
    // completion when the next frame_start packet arrives.
    writeScarletbookAudioSector(image, kTrack1Lsn, true, true, sequencePayload(0x41, 24));
    writeScarletbookAudioSector(image, kTrack1Lsn + 1, true, false, sequencePayload(0x51, 24));
    writeScarletbookAudioSector(image, kTrack2Lsn, true, true, sequencePayload(0x61, 24));
    writeScarletbookAudioSector(image, kTrack2Lsn + 1, true, true, sequencePayload(0x71, 24));
  } else {
    writeScarletbookAudioSector(image, kTrack1Lsn, false, true, sequencePayload(0x80, pcmSectorBytes));
    writeScarletbookAudioSector(image, kTrack1Lsn + 1, false, true, sequencePayload(0x90, pcmSectorBytes));
    writeScarletbookAudioSector(image, kTrack2Lsn, false, true, sequencePayload(0xa0, pcmSectorBytes));
    writeScarletbookAudioSector(image, kTrack2Lsn + 1, false, true, sequencePayload(0xb0, pcmSectorBytes));
  }
  writeScarletbookAudioSector(image, kMcTrackLsn, false, true, sequencePayload(0x20, multichannelSectorBytes));
  writeScarletbookAudioSector(image, kMcTrackLsn + 1, false, true, sequencePayload(0x30, multichannelSectorBytes));

  std::ofstream out(path, std::ios::binary);
  out.write(reinterpret_cast<const char*>(image.data()), static_cast<std::streamsize>(image.size()));
  return path;
}

} // namespace twilight::test_media
