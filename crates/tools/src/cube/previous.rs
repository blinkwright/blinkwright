//! Previously shipped checksums for offline use. The recommended versions
//! and new project defaults stay in the regular Cube catalog.
use super::{CubePackage, MANIFEST, Part, Sources, Tool, archive, cube_of, file};

pub(crate) const PREVIOUS: &[CubePackage] = &[cube_of!(
    CubeF4,
    "F4",
    "f4",
    "1.28.3",
    "cm4",
    "STM32F401xE",
    &[
        Part {
            url: archive!(
                "STMicroelectronics/stm32f4xx-hal-driver",
                "b6f0ed3829f3829eb358a2e7417d80bba1a42db7"
            ),
            size: 1_496_391,
            sha256: "db48e624fd80cc87d1ac4c2797c3e8dbba87710297c39e99e9b6db6005d4d181",
            from: "",
            to: "Drivers/STM32F4xx_HAL_Driver",
        },
        Part {
            url: archive!(
                "STMicroelectronics/cmsis-device-f4",
                "3c77349ce04c8af401454cc51f85ea9a50e34fc1"
            ),
            size: 3_110_433,
            sha256: "a6d6001845f236d17dc5aa721a0e8a1bc011739a055095a40f37164e8e71ce79",
            from: "",
            to: "Drivers/CMSIS/Device/ST/STM32F4xx",
        },
        // Version 5.9.0, whose headers are those of the release.
        Part {
            url: archive!(
                "STMicroelectronics/cmsis-core",
                "1a2f783395dd72778a98ebe7771f36ca1c30a35e"
            ),
            size: 23_312_752,
            sha256: "4a5e146a7141891c1d47a19418b9231159fde9f299079851313b23990afda51f",
            from: "Include",
            to: "Drivers/CMSIS/Include",
        },
        Part {
            url: file!(
                "STMicroelectronics/STM32CubeF4",
                "94cae6e83f00e276a11957e7833c01ac3d0bd7af",
                "Drivers/CMSIS/LICENSE.txt"
            ),
            size: 11_357,
            sha256: "b40930bbcf80744c86c46a12bc9da056641d722716c378f5659b9e555ef833e1",
            from: "",
            to: "Drivers/CMSIS/LICENSE.txt",
        },
        Part {
            url: file!(
                "STMicroelectronics/STM32CubeF4",
                "94cae6e83f00e276a11957e7833c01ac3d0bd7af",
                "package.xml"
            ),
            size: 252,
            sha256: "2ca0b2176def28e82823a90254da021ca0de0e42e3bac6822a3c02480bde36d4",
            from: "",
            to: MANIFEST,
        },
    ]
)];
