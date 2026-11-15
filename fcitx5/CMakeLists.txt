cmake_minimum_required(VERSION 3.22)
project(fcitx5-shunzhu VERSION 0.1.0 LANGUAGES CXX)

include(GNUInstallDirs)
find_package(Fcitx5Core 5.0.0 REQUIRED)
find_package(Fcitx5Utils 5.0.0 REQUIRED)

if(EXISTS "${FCITX_INSTALL_CMAKECONFIG_DIR}/Fcitx5Utils/Fcitx5CompilerSettings.cmake")
    include("${FCITX_INSTALL_CMAKECONFIG_DIR}/Fcitx5Utils/Fcitx5CompilerSettings.cmake")
else()
    set(CMAKE_CXX_STANDARD 17)
    set(CMAKE_CXX_STANDARD_REQUIRED ON)
endif()

# fcitx5 的安裝路徑（Fcitx5Utils 提供；沒有就用一般路徑）
if(NOT FCITX_INSTALL_LIBDIR)
    set(FCITX_INSTALL_LIBDIR "${CMAKE_INSTALL_FULL_LIBDIR}")
endif()
if(NOT FCITX_INSTALL_PKGDATADIR)
    set(FCITX_INSTALL_PKGDATADIR "${CMAKE_INSTALL_FULL_DATADIR}/fcitx5")
endif()

# 用 Corrosion 編 Rust 引擎（shunzhu-ffi 靜態庫）
include(FetchContent)
FetchContent_Declare(
    Corrosion
    GIT_REPOSITORY https://github.com/corrosion-rs/corrosion.git
    GIT_TAG v0.5.2
)
FetchContent_MakeAvailable(Corrosion)
corrosion_import_crate(
    MANIFEST_PATH "${CMAKE_CURRENT_SOURCE_DIR}/../Cargo.toml"
    CRATES shunzhu-ffi
    CRATE_TYPES staticlib
    PROFILE release
)

add_library(shunzhu MODULE src/engine.cpp)
set_target_properties(shunzhu PROPERTIES PREFIX "")
target_include_directories(shunzhu PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/../ffi/include")
target_link_libraries(shunzhu PRIVATE Fcitx5::Core Fcitx5::Utils shunzhu_ffi)
install(TARGETS shunzhu DESTINATION "${FCITX_INSTALL_LIBDIR}/fcitx5")

configure_file(data/shunzhu-addon.conf.in "${CMAKE_CURRENT_BINARY_DIR}/shunzhu-addon.conf" @ONLY)
install(FILES "${CMAKE_CURRENT_BINARY_DIR}/shunzhu-addon.conf"
        DESTINATION "${FCITX_INSTALL_PKGDATADIR}/addon" RENAME shunzhu.conf)
install(FILES data/shunzhu.conf DESTINATION "${FCITX_INSTALL_PKGDATADIR}/inputmethod")

# 詞庫與語言模型
set(SHUNZHU_DATA "${CMAKE_CURRENT_SOURCE_DIR}/../engine/data")
install(FILES "${SHUNZHU_DATA}/mcbopomofo.tsv" DESTINATION "${FCITX_INSTALL_PKGDATADIR}/shunzhu")
foreach(f bigram.tsv unigram.tsv)
    if(EXISTS "${SHUNZHU_DATA}/${f}")
        install(FILES "${SHUNZHU_DATA}/${f}" DESTINATION "${FCITX_INSTALL_PKGDATADIR}/shunzhu")
    else()
        message(WARNING "沒有 ${f}，選字只會用詞庫詞頻（見 README 的「語言模型」）")
    endif()
endforeach()
