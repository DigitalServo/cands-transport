use super::*;

const MTU: usize = 64;

fn packets(middleware: &mut CyphalMiddleware<MTU>, payload: &[u8]) -> Vec<CyphalRxPacket<MTU>> {
    middleware.create_response_data(1, 0x82, payload, payload.len()).unwrap()
        .iter()
        .map(|x| middleware.parse_frame(x.xid, &x.payload[..x.payload_size]).unwrap())
        .collect()
}

fn payload(len: usize) -> Vec<u8> {
    (0..len).map(|x| (x * 7 + 1) as u8).collect()
}

/// It covers all positions of padding and CRC, including CRC split into two frames (e.g., 125 bytes).
#[test]
fn round_trip_at_any_length() {
    let mut middleware = CyphalMiddleware::<MTU>::new(127);
    let mut assembler = CyphalRxAssembler::new();

    for len in 0..=400 {
        let sent = payload(len);
        let packets = packets(&mut middleware, &sent);
        let (last, preceding) = packets.split_last().unwrap();
        for packet in preceding {
            assert!(assembler.push(packet).unwrap().is_none());
        }
        let received = assembler.push(last).unwrap().unwrap();
        assert_eq!(received.payload[..len], sent);
        assert!(received.payload[len..].iter().all(|&x| x == 0));
        assert!(received.payload_size >= len);
        assert_eq!((received.props.port_id, received.props.source_node_id, received.props.destination_node_id), (0x82, 127, 1));
    }
}

/// A lost frame must not affect the following transfers.
#[test]
fn recover_from_lost_frame() {
    for lost in 0..3 {
        let mut middleware = CyphalMiddleware::<MTU>::new(127);
        let mut assembler = CyphalRxAssembler::new();
        let sent = payload(150);

        for (i, packet) in packets(&mut middleware, &sent).iter().enumerate() {
            if i != lost {
                assert!(!matches!(assembler.push(packet), Ok(Some(_))));
            }
        }

        let packets = packets(&mut middleware, &sent);
        assert!(assembler.push(&packets[0]).unwrap().is_none());
        assert!(assembler.push(&packets[1]).unwrap().is_none());
        assert_eq!(assembler.push(&packets[2]).unwrap().unwrap().payload[..150], sent);
    }
}

#[test]
fn reject_corrupted_transfer() {
    let mut middleware = CyphalMiddleware::<MTU>::new(127);
    let mut assembler = CyphalRxAssembler::new();
    let mut packets = packets(&mut middleware, &payload(100));
    packets[0].payload[10] ^= 1;
    assembler.push(&packets[0]).unwrap();
    assert_eq!(assembler.push(&packets[1]).unwrap_err(), CyphalError::CrcMismatch);
}

#[test]
fn reject_frame_without_tail_byte() {
    let middleware = CyphalMiddleware::<MTU>::new(127);
    assert_eq!(middleware.parse_frame(0, &[]).unwrap_err(), CyphalError::InvalidFrameLength);
}

#[test]
fn reject_invalid_id() {
    let mut middleware = CyphalMiddleware::<MTU>::new(127);
    assert_eq!(middleware.create_request_data(128, 1, &[0], 1).unwrap_err(), CyphalError::InvalidNodeId);
    assert_eq!(middleware.create_request_data(1, 512, &[0], 1).unwrap_err(), CyphalError::InvalidServiceId);
    assert_eq!(middleware.create_message_data(8192, &[0], 1).unwrap_err(), CyphalError::InvalidSubjectId);
}
