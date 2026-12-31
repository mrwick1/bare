use super::asm::{Asm, Cond, ZR};

/// Each word is what `clang -arch arm64 -march=armv8.3-a` makes for the instruction in the comment.
#[test]
fn the_words_are_those_of_the_system_assembler() {
    let mut a = Asm::default();
    let l = a.label();
    a.bc(Cond::Eq, l); // b.eq L
    a.bind(l);
    a.cbz(3, l); // L: cbz x3, L
    a.cbzw(3, l);
    a.cbnzw(3, l);
    a.br(5);
    a.blr(16);
    a.ret();
    a.mov(1, 2);
    a.movw(1, 2);
    a.movz(3, 0xFFF9, 3);
    a.movk(3, 7, 2);
    a.ldr(1, 20, 72);
    a.str(1, 20, 72);
    a.ldrw(1, 20, 72);
    a.strw(1, 20, 72);
    a.ldur(1, 20, -64);
    a.ldrx(0, 2, 11, false);
    a.ldrx(0, 2, 11, true);
    a.ldrb(0, 6, 8);
    a.stp_sp(19, 20, 2);
    a.ldp_sp(19, 20, 2);
    a.push_sp(29, 30, 12);
    a.pop_sp(29, 30, 12);
    a.add(1, 2, 3, 3);
    a.addw(9, 8, 4);
    a.subw(17, 9, 22);
    a.addi(1, 2, 0x4005);
    a.subi(1, 2, 80);
    a.subiw(9, 9, 1);
    a.step_flags(1, 0, true);
    a.step_flags(1, 0, false);
    a.cmp(0, 1);
    a.cmpw(0, 1);
    a.cmpiw(17, 5);
    a.cset_eq(0);
    a.orr(0, 1, 23);
    a.andw(0, 0, 1);
    a.orrw(0, 0, 1);
    a.eorw(0, 0, 1);
    a.lsri(9, 1, 48);
    a.lsriw(0, 1, 3);
    a.asriw(0, 1, 3);
    a.lsliw(0, 1, 3);
    a.lsliw(0, 1, 0);
    a.ubfx(2, 1, 0, 48);
    a.ubfx(10, 9, 40, 1);
    a.fmov_to_d(0, 3);
    a.fmov_from_d(3, 0);
    a.ucvtf(0, 3);
    a.fjcvtzs(3, 0);
    assert!(a.link());
    let want: [u32; 51] = [
        0x54000020, 0xb4000003, 0x34ffffe3, 0x35ffffc3, 0xd61f00a0, 0xd63f0200, 0xd65f03c0, 0xaa0203e1, 0x2a0203e1, 0xd2ffff23,
        0xf2c000e3, 0xf9402681, 0xf9002681, 0xb9404a81, 0xb9004a81, 0xf85c0281, 0xf86b6840, 0xf86b7840, 0x386868c0, 0xa90153f3,
        0xa94153f3, 0xa9ba7bfd, 0xa8c67bfd, 0x8b030c41, 0x0b040109, 0x4b160131, 0x91401041, 0x91001421, 0xd1014041, 0x51000529,
        0x31000401, 0x71000401, 0xeb01001f, 0x6b01001f, 0x7100163f, 0x1a9f17e0, 0xaa170020, 0x0a010000, 0x2a010000, 0x4a010000,
        0xd370fc29, 0x53037c20, 0x13037c20, 0x531d7020, 0x53007c20, 0xd340bc22, 0xd368a12a, 0x9e670060, 0x9e660003, 0x1e630060,
        0x1e7e0003,
    ];
    for (i, (got, want)) in a.words.iter().zip(want).enumerate() {
        assert_eq!(*got, want, "instruction {i}: {got:08x}, not {want:08x}");
    }
    assert_eq!(a.words.len(), want.len());
}

#[test]
fn a_constant_takes_only_its_nonzero_parts() {
    let words = |v| {
        let mut a = Asm::default();
        a.imm(ZR, v);
        a.words.len()
    };
    assert_eq!([words(0), words(7), words(7 << 48), words(u64::MAX)], [1, 1, 1, 4]);
}

#[test]
#[should_panic(expected = "not bound")]
fn a_jump_to_no_place_does_not_link() {
    let mut a = Asm::default();
    let l = a.label();
    a.b(l);
    let _ = a.link();
}
